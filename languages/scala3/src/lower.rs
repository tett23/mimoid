//! CST -> `FrontendCoreModule` lowering for Scala 3 via `libpeghs` (`Scala3.hpeg`).

use crate::classes::{
    ANON_MEMBER_PREFIX, BY_NAME, ClassFieldMeta, ClassKind, ClassMethodMeta, OBJ_INST_SUFFIX,
    OBJ_META_SUFFIX, ScalaClassMeta, ScalaValKind, TAG_INST, VAL_INIT_SUFFIX, VAL_META_PREFIX,
    VAL_SET_OP_SUFFIX, VT_CLASS, VT_IS, VT_UNCAUGHT, collect_pattern_vars, env_anon_members,
    env_class_metas, env_val_metas, exact_nested_class, field_cell_name, is_throwable,
    library_exception, linearized_ancestors, obj_meta_key, parent_constr_apps, resolve_parent,
    resolve_parent_symbol, vt_call, vt_call_or, vt_key_field_get, vt_key_field_set, vt_key_method,
    vt_key_setter, vt_key_super,
};
use crate::runtime::{double_text, equals_null, float_text, string_equals, string_text};
use crate::typeck::infer::{BIG_INT, RANGE, VECTOR, element_of, flat_map_class, parameters_of};
use crate::typeck::{
    DefSigMeta, ExtensionCandidate, ImplicitCandidate, ResolvedDict, collect_direct_placeholders,
    env_def_sigs, env_ext_candidates, env_given_candidates, extract_type_params_and_bounds,
    fresh_var_map, instantiate_ty, is_underscore, normalize_con_name, parse_scala_type,
    resolve_implicit, ty_head_con,
};
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, PrimOp,
};
use mimoid_lang_common::ast_kit::{
    Pat, PatArm, collect_free_vars, compile_pat_arms_or, fold_infix,
};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::early_return::misplaced_return;
use mimoid_lang_common::escape;
use mimoid_lang_common::infer::{Overload, place_of};
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, call_closure, case_expr, clean_sym, ctor_hash, float_lit,
    host_call, if_else, int, let_in, make_con, make_module, perform, prim, rt_host_effect,
    rt_println, simple_fn, str_lit, throw_expr, try_catch, unit, unsupported, var,
};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind, generated_symbol,
    qualified_symbol, symbol_name, symbol_part,
};
use mimoid_lang_common::peghs::{
    CstNode, PeghsGrammar, unknown_module, unsupported_declaration, unsupported_expression,
    unsupported_pattern,
};
use mimoid_lang_common::types::{Subst, Ty, unify};
pub(crate) use numbers::constant_type;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;
use unmatched::Matched;

mod any;
mod cases;
mod choose;
mod exceptions;
mod format;
mod numbers;
mod regex;
mod returns;
mod types;
mod unmatched;

use cases::Layout;
use choose::TypeFunctions;
use format::Piece;
use returns::{Place, Returns};

pub(crate) const SCALA3_GRAMMAR: &str = include_str!("../grammar/Scala3.hpeg");
const SCALA3_TRIVIA: &[&str] = &["Ws", "Comment", "Newline"];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE3: u32 = 105;
const TAG_TUPLE4: u32 = 106;
const BAOS: &str = "scala__runtime__ByteArrayOutputStream";
const OUTPUT_STREAM_WRITER: &str = "scala__runtime__OutputStreamWriter";
const BUFFERED_WRITER: &str = "scala__runtime__BufferedWriter";
const PRINT_WRITER: &str = "scala__runtime__PrintWriter";
const ATOMIC_LONG: &str = "scala__runtime__AtomicLong";
const WRITER: &str = "scala__runtime__Writer";
const BYTE_BUFFER: &str = "scala__runtime__ByteBuffer";
const JPATH: &str = "scala__runtime__JPath";
const RANDOM: &str = "scala__util__Random";
const REGEX: &str = "scala__util__matching__Regex";
const JITERATOR: &str = "scala__runtime__JIterator";
const JITERABLE: &str = "scala__runtime__JIterable";
const JLIST: &str = "scala__runtime__JList";
const JSET: &str = "scala__runtime__JSet";
const JENUMERATION: &str = "scala__runtime__JEnumeration";
const IMMUT_MAP: &str = "scala__collection__immutable__Map";
const IMMUT_SET: &str = "scala__collection__immutable__Set";
const MUT_MAP: &str = "scala__collection__mutable__Map";
const ITERATOR: &str = "scala__collection__Iterator";
const ITERABLE: &str = "scala__collection__Iterable";
const LAZY_LIST: &str = "scala__collection__immutable__LazyList";
const ARRAY_SEQ: &str = "scala__collection__immutable__ArraySeq";
const VIS_META_PREFIX: &str = "%vis:";

fn stdlib_constant(path: &str) -> Option<TypedExpr> {
    match path {
        "java.io.File.separatorChar" => {
            let ch = Ty::Con("Char".to_owned());
            let value = TypedExpr::scalar(int('/' as i64)).with_ty(ch.clone());
            Some(TypedExpr { full: ch, ..value })
        }
        "scala.compiletime.uninitialized" | "compiletime.uninitialized" => {
            Some(TypedExpr::scalar(int(0))) // default: Scala 3 compiletime.uninitialized yields JVM zero/null value
        }
        _ => None,
    }
}

pub(crate) fn stdlib_constant_type(path: &str) -> Option<Ty> {
    stdlib_constant(path).map(|e| e.known_type())
}

/// Standard-library roots whose `import`s are skipped instead of reported as an unknown
/// module until a later ADR adds the standard library (ADR 0052). Scala imports `scala.*`
/// by default, so the subpackages of `scala` may also be named without the prefix. A module
/// among the inputs with the same path takes precedence.
pub const STDLIB_ROOTS: &[&str] = &[
    "scala",
    "java",
    "javax",
    "jdk",
    "sun",
    "Predef",
    "Console",
    // Subpackages of `scala`, visible without the `scala.` prefix.
    "annotation",
    "beans",
    "collection",
    "compiletime",
    "concurrent",
    "deriving",
    "io",
    "language",
    "math",
    "quoted",
    "ref",
    "reflect",
    "runtime",
    "sys",
    "util",
];

fn is_stdlib_path(parts: &[String]) -> bool {
    let parts = match parts.first().map(String::as_str) {
        Some("_root_") => &parts[1..],
        _ => parts,
    };
    parts
        .first()
        .is_some_and(|p| STDLIB_ROOTS.contains(&p.as_str()))
}

fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(SCALA3_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache Scala3 grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, SCALA3_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The Scala 3 frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse: |src| parse(&src.text),
    collect_interface: |src, cst, idx| collect_interface(&src.path, cst, idx),
    compile_source: |src, cst, idx, is_entry, env| {
        compile_source(&src.path, cst, idx, is_entry, env)
    },
    dump_cst,
    compile_library: Some(crate::classes::finish_program),
    infer: Some(crate::typeck::infer::infer),
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    let mut cst = parse_tree(source)?;
    crate::comprehensions::rewrite(&mut cst);
    Ok(cst)
}

/// The tree of `source` as the grammar gives it, before it is rewritten.
///
/// # Errors
/// If the grammar does not accept `source`.
pub fn parse_tree(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, SCALA3_TRIVIA)?.cst)
}

/// The modules and names one file defines (ADR 0052): the definitions at the top of the
/// file belong to its `package` path, those of an `object` to the package path plus the
/// object name, and the cases of an `enum` to the path of the enum. A nested `object` or a
/// `package a { ... }` block adds its name to the enclosing path (ADR 0056). `private` and
/// `protected` members are not public.
pub fn collect_interface(
    _path: &Path,
    cst: &CstNode,
    input_index: usize,
) -> Result<ModuleInterface, String> {
    Ok(ModuleInterface {
        input_index,
        modules: interface_modules(cst)
            .into_iter()
            .map(|(path, names)| ModuleEntry::new(path, names))
            .collect(),
    })
}

pub fn compile_source(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
    is_entry: bool,
    env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    let mut ctx = LowerCtx::new(input_index, Rc::new(env.clone()));
    ctx.file = path.to_string_lossy().into();
    if input_index >= crate::stdlib::STDLIB_INPUT_BASE {
        ctx.embedded = true;
    } else if let Some(param) = by_name_param(cst) {
        return Err(unsupported_expression(param));
    } else if let Some(err) = ctx.unsupported_form() {
        return Err(err);
    }
    ctx.lower_compilation_unit(cst, is_entry)?;
    ctx.drain_arms()?;
    if let Some(err) = ctx.funcs.iter().find_map(|f| misplaced_return(&f.body)) {
        return Err(err);
    }
    let writes_uncaught = ctx.funcs.iter().any(|f| f.name == "mimoid_entry");
    let mut module = make_module("scala3", ctx.ctors, ctx.funcs);
    if writes_uncaught {
        let params = [
            FrontendValType::Scalar,
            FrontendValType::HeapPtr,
            FrontendValType::Scalar,
        ];
        module
            .host_effects
            .push(rt_host_effect("rt_hput_bytes", &params));
    }
    crate::classes::register_used_host_effects(&mut module);
    Ok(module)
}

/// The `TopStat` nodes of a compilation unit.
pub(crate) fn top_stats(root: &CstNode) -> Vec<&CstNode> {
    let mut stats = Vec::new();
    for ch in &root.children {
        if ch.kind == "TopStats" {
            collect_list_nodes(ch, "TopStat", "TopMore", "TopStats", &mut stats);
        }
    }
    stats
}

/// The package of a file: the names of its `package` clauses without a body, joined. A file
/// without one is in the root package.
pub(crate) fn package_path(stats: &[&CstNode]) -> ModulePath {
    ModulePath(
        stats
            .iter()
            .filter_map(|s| s.child_rule("Packaging"))
            .filter(|p| p.child_rule("PackageBody").is_none())
            .filter_map(|p| p.child_rule("QualId"))
            .flat_map(|q| q.child_rules("Id").into_iter().map(node_id_text))
            .collect(),
    )
}

/// The `TemplateStat` nodes in the body of an `object`, `class` or `enum`.
pub(crate) fn template_stats(node: &CstNode) -> Vec<&CstNode> {
    let mut tstats = Vec::new();
    if let Some(tmpl) = node.child_rule("Template")
        && let Some(tb) = tmpl.child_rule("TemplateBody")
        && let Some(ts) = tb.child_rule("TemplateStats")
    {
        collect_list_nodes(
            ts,
            "TemplateStat",
            "TemplateMore",
            "TemplateStats",
            &mut tstats,
        );
    }
    tstats
}

/// Whether a statement has a `private` or `protected` modifier.
fn is_private(stat: &CstNode) -> bool {
    stat.child_rule("Modifiers").is_some_and(|m| {
        m.child_rules("Modifier").iter().any(|md| {
            let t = md.collect_text();
            t.starts_with("private") || t.starts_with("protected")
        })
    })
}

/// The scope qualifier of `private[scope]` or `protected[scope]`, excluding `this`.
fn private_qualifier(stat: &CstNode) -> Option<String> {
    let m = stat.child_rule("Modifiers")?;
    for md in m.child_rules("Modifier") {
        let t = md.collect_text();
        let rest = t
            .strip_prefix("private")
            .or_else(|| t.strip_prefix("protected"))?
            .trim_start();
        if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.split(']').next()) {
            let q = inner.trim();
            if !q.is_empty() && q != "this" {
                return Some(q.to_owned());
            }
        }
    }
    None
}

fn push_vis_meta(names: &mut Vec<ExportedName>, start: usize, stat: &CstNode) {
    let Some(qual) = private_qualifier(stat) else {
        return;
    };
    let metas: Vec<ExportedName> = names[start..]
        .iter()
        .filter(|e| !e.name.starts_with('%') && !e.public)
        .map(|e| ExportedName {
            name: format!("{VIS_META_PREFIX}{}", e.symbol),
            symbol: qual.clone(),
            kind: NameKind::Value,
            public: false,
        })
        .collect();
    names.extend(metas);
}

type InterfaceModules = Vec<(ModulePath, Vec<ExportedName>)>;

fn interface_modules(cst: &CstNode) -> InterfaceModules {
    let stats = top_stats(cst);
    let package = package_path(&stats);
    // The enclosing packages, so that `import a.*` of a package with only subpackages resolves.
    let mut out: InterfaceModules = (0..package.0.len())
        .map(|k| (ModulePath(package.0[..k].to_vec()), Vec::new()))
        .collect();
    collect_stats(&package, &stats, &mut out);
    let anon_members = collect_anon_member_exports(cst);
    if !anon_members.is_empty()
        && let Some((_, names)) = out.iter_mut().rfind(|(m, _)| *m == package)
    {
        names.extend(anon_members);
    }
    out
}

fn collect_anon_member_exports(cst: &CstNode) -> Vec<ExportedName> {
    let mut seen = BTreeSet::new();
    for nb in cst.find_all("NewBody") {
        let tstats = template_stats_from_body_container(nb);
        let (fields, methods, _) = collect_template_members(&tstats);
        for f in fields {
            seen.insert(f.name);
        }
        for m in methods {
            seen.insert(m.name);
        }
    }
    seen.into_iter()
        .map(|name| ExportedName {
            name: format!("{ANON_MEMBER_PREFIX}{name}"),
            symbol: name,
            kind: NameKind::Value,
            public: false,
        })
        .collect()
}

/// The names of the top statements `stats` of the package `module`, and of the modules
/// nested in them (ADR 0056): `object`s and `package a { ... }` blocks.
fn collect_stats(module: &ModulePath, stats: &[&CstNode], out: &mut InterfaceModules) {
    let mut names = Vec::new();
    let mut given_idx = 0usize;
    let mut ext_idx = 0usize;
    let overloads = overloaded_defs(stats);
    for stat in stats {
        if let Some(pkg) = stat.child_rule("Packaging") {
            if let Some(obj) = pkg.child_rule("ObjectDef") {
                collect_object(module, obj, true, &mut names, out);
            } else if let Some((path, body)) = packaging_block(module, pkg) {
                out.extend(
                    (module.0.len() + 1..path.0.len())
                        .map(|k| (ModulePath(path.0[..k].to_vec()), Vec::new())),
                );
                collect_stats(&path, &body, out);
            }
            continue;
        }
        if let Some(ext) = stat.child_rule("Extension") {
            names.extend(extension_exports(module, ext, &mut ext_idx));
            continue;
        }
        let Some(def) = stat.child_rule("Def") else {
            continue;
        };
        let public = !is_private(stat);
        let is_implicit = stat_has_keyword(stat, "implicit");
        let start = names.len();
        if let Some(dd) = def.child_rule("DefDef") {
            names.extend(
                def_export_in(module, dd, public, is_implicit, &overloads)
                    .into_iter()
                    .flatten(),
            );
        } else if let Some(pd) = def.child_rule("PatDef") {
            names.extend(patdef_exports(module, stat, def, pd, public));
        } else if let Some(tmpl) = def.child_rule("TmplDef") {
            collect_tmpl(
                module,
                tmpl,
                public,
                is_implicit,
                None,
                &overloads,
                &mut given_idx,
                &mut ext_idx,
                &mut names,
                out,
            );
        }
        push_vis_meta(&mut names, start, stat);
    }
    out.push((module.clone(), names));
}

/// Whether the statement has the annotation `@main` or `@scala.main`.
fn has_main_annotation(stat: &CstNode) -> bool {
    stat.child_rule("Annotations").is_some_and(|annotations| {
        annotations
            .child_rules("Annotation")
            .iter()
            .filter_map(|a| a.child_rule("SimpleType1"))
            .any(|ty| matches!(ty.collect_text().trim(), "main" | "scala.main"))
    })
}

fn main_uses_cli_args(dd: &CstNode) -> bool {
    let Some((pname, _, _)) = dd
        .child_rule("DefParamClauses")
        .and_then(|c| extract_def_params(c).into_iter().next())
    else {
        return false;
    };
    fn scan(node: &CstNode, pname: &str) -> bool {
        if node.kind == "SimpleExpr"
            && let Some(se0) = node.child_rule("SimpleExpr0")
            && se0.collect_text().trim() == pname
        {
            let tails = node.child_rules("SimpleExprTail");
            if tails.len() == 1
                && tails[0].child_rule("Id").map(node_id_text).as_deref() == Some("length")
                && tails[0].child_rule("ArgumentExprs").is_none()
            {
                return false;
            }
            return true;
        }
        if node.kind == "Id" && node_id_text(node) == pname {
            return true;
        }
        node.children.iter().any(|c| scan(c, pname))
    }
    dd.children.iter().any(|c| {
        !matches!(
            c.kind.as_str(),
            "Id" | "DefParamClauses" | "DefTypeParamClause" | "Type"
        ) && scan(c, &pname)
    })
}

/// The full path and the top statements of a `package a.b { ... }` block inside `module`
/// (ADR 0056): `module` plus `a.b`, plus the `package` clauses without a body at the top of
/// the block. `None` for a `package` clause without a body.
pub(crate) fn packaging_block<'a>(
    module: &ModulePath,
    pkg: &'a CstNode,
) -> Option<(ModulePath, Vec<&'a CstNode>)> {
    let body = pkg.child_rule("PackageBody")?;
    let qual = pkg.child_rule("QualId")?;
    let stats = top_stats(body);
    let path = ModulePath(
        module
            .0
            .iter()
            .cloned()
            .chain(qual.child_rules("Id").into_iter().map(node_id_text))
            .chain(package_path(&stats).0)
            .collect(),
    );
    Some((path, stats))
}

#[allow(clippy::too_many_arguments)]
fn collect_tmpl(
    module: &ModulePath,
    tmpl: &CstNode,
    public: bool,
    is_implicit: bool,
    enclosing_class: Option<&str>,
    overloaded: &BTreeSet<String>,
    given_idx: &mut usize,
    ext_idx: &mut usize,
    names: &mut Vec<ExportedName>,
    out: &mut InterfaceModules,
) {
    if let Some(obj) = tmpl.child_rule("ObjectDef") {
        collect_object(module, obj, public, names, out);
        if is_implicit && let Some(oname) = obj.child_rule("Id").map(node_id_text) {
            let osym = qualified_symbol(module, &oname);
            let meta = build_class_meta(module, &osym, ClassKind::Object, obj, None);
            let res_ty = meta
                .parent_refs
                .first()
                .map(|p| Ty::Con(normalize_con_name(&p.join("."))))
                .unwrap_or_else(|| Ty::Con(oname.clone()));
            names.push(
                ImplicitCandidate {
                    symbol: format!("{osym}{OBJ_INST_SUFFIX}"),
                    module_path: module.clone(),
                    name: oname,
                    is_given: false,
                    is_val: true,
                    type_params: Vec::new(),
                    context: Vec::new(),
                    result_ty: res_ty,
                }
                .to_exported(),
            );
        }
    } else if let Some(gd) = tmpl.child_rule("GivenDef") {
        let info = extract_given_info(module, gd, *given_idx);
        *given_idx += 1;
        let sym = qualified_symbol(module, &info.name);
        names.push(ExportedName {
            name: info.name.clone(),
            symbol: sym.clone(),
            kind: NameKind::Function {
                arity: info.context.len(),
            },
            public,
        });
        names.push(
            ImplicitCandidate {
                symbol: sym,
                module_path: module.clone(),
                name: info.name,
                is_given: true,
                is_val: false,
                type_params: info.type_params,
                context: info.context.into_iter().map(|(_, ty)| ty).collect(),
                result_ty: info.result_ty,
            }
            .to_exported(),
        );
    } else if let Some(cd) = tmpl.child_rule("ClassDef") {
        if let Some((symbol, name, fields)) = class_ctor(module, cd) {
            let kind = if has_kw(tmpl, "trait") {
                ClassKind::Trait
            } else if has_kw(tmpl, "case") {
                ClassKind::CaseClass
            } else {
                ClassKind::Class
            };
            let outer_class = if matches!(kind, ClassKind::Class | ClassKind::Trait) {
                enclosing_class.map(str::to_owned)
            } else {
                None
            };
            let meta = build_class_meta(module, &symbol, kind, cd, outer_class);
            let ctor_exported = if matches!(kind, ClassKind::CaseClass)
                || (kind == ClassKind::Class
                    && meta.outer_class.is_none()
                    && !meta.has_body_defs
                    && meta.parent_refs.is_empty())
            {
                Some(ctor_export(
                    name.clone(),
                    symbol.clone(),
                    fields.len(),
                    public,
                ))
            } else if kind != ClassKind::Trait {
                Some(ExportedName {
                    name: name.clone(),
                    symbol: format!("{symbol}__new"),
                    kind: NameKind::Function {
                        arity: meta.ctor_params.len(),
                    },
                    public,
                })
            } else {
                None
            };
            if let Some(exported) = ctor_exported {
                if overloaded.contains(&name) {
                    names.push(ExportedName {
                        name: format!("{OVERLOAD_EXPORT}{}", exported.symbol),
                        ..exported.clone()
                    });
                }
                names.push(exported);
            }
            if is_implicit && let Some(recv_ty) = extract_first_cls_param_ty(cd) {
                for m in &meta.methods {
                    if !m.is_abstract {
                        let tag = format!("{symbol}__{}_{}", m.name, *ext_idx);
                        *ext_idx += 1;
                        names.push(
                            ExtensionCandidate {
                                method_name: m.name.clone(),
                                target_symbol: format!("{symbol}__{}", m.name),
                                module_path: module.clone(),
                                type_params: Vec::new(),
                                receiver_ty: recv_ty.clone(),
                                leading_implicits: Vec::new(),
                                trailing_implicits: Vec::new(),
                                value_params: vec![Ty::Undetermined; m.arity],
                                return_ty: Ty::Undetermined,
                                via_wrapper_ctor: Some(format!("{symbol}__new")),
                            }
                            .to_exported(&tag),
                        );
                    }
                }
            }
            names.push(meta.to_exported());
            let nested_path = module.child(&name);
            let mut nested_names = Vec::new();
            let mut nested_given = 0usize;
            let mut nested_ext = 0usize;
            let nested_stats = template_stats(cd);
            let nested_overloads = overloaded_defs(&nested_stats);
            for ts in nested_stats {
                if let Some(def) = ts.child_rule("Def")
                    && let Some(nested_tmpl) = def.child_rule("TmplDef")
                    && nested_tmpl.child_rule("ClassDef").is_some()
                {
                    collect_tmpl(
                        &nested_path,
                        nested_tmpl,
                        !is_private(ts),
                        stat_has_keyword(ts, "implicit"),
                        Some(&symbol),
                        &nested_overloads,
                        &mut nested_given,
                        &mut nested_ext,
                        &mut nested_names,
                        out,
                    );
                }
            }
            if !nested_names.is_empty() {
                out.push((nested_path, nested_names));
            }
        }
    } else if let Some(ed) = tmpl.child_rule("EnumDef")
        && let Some((path, cases)) = enum_cases(module, ed)
    {
        let enum_name = ed.child_rule("Id").map(node_id_text).unwrap_or_default();
        let enum_sym = qualified_symbol(module, &enum_name);
        let enum_meta = build_enum_meta(module, &enum_sym, &path, ed, &cases);
        let mut enum_exports: Vec<ExportedName> = cases
            .into_iter()
            .map(|(symbol, name, fields)| ctor_export(name, symbol, fields.len(), true))
            .collect();
        for ts in template_stats(ed) {
            let Some(def) = ts.child_rule("Def") else {
                continue;
            };
            let pub_m = !is_private(ts);
            if let Some(dd) = def.child_rule("DefDef") {
                enum_exports.extend(def_export(&path, dd, pub_m, false).into_iter().flatten());
            } else if let Some(pd) = def.child_rule("PatDef") {
                enum_exports.extend(patdef_exports(&path, ts, def, pd, pub_m));
            }
        }
        names.push(enum_meta.to_exported());
        out.push((path, enum_exports));
    }
}

/// The names of an `object` in `module`, and of the `object`s nested in it (ADR 0056). The
/// object itself is a `Module` name of `module`, not public when it is `private` or
/// `protected` (ADR 0052 `I7`).
fn collect_object(
    module: &ModulePath,
    obj: &CstNode,
    public: bool,
    parent: &mut Vec<ExportedName>,
    out: &mut InterfaceModules,
) {
    let Some(name) = obj.child_rule("Id").map(node_id_text) else {
        return;
    };
    let path = module.child(&name);
    let obj_sym = qualified_symbol(module, &name);
    parent.push(ExportedName {
        symbol: obj_sym.clone(),
        name,
        kind: NameKind::Module,
        public,
    });
    let obj_meta = build_class_meta(module, &obj_sym, ClassKind::Object, obj, None);
    if !obj_meta.parent_refs.is_empty() {
        parent.push(obj_meta.to_exported());
    }
    let mut names = Vec::new();
    let mut given_idx = 0usize;
    let mut ext_idx = 0usize;
    let stats = template_stats(obj);
    let overloads = overloaded_defs(&stats);
    for ts in stats {
        if let Some(ext) = ts.child_rule("Extension") {
            names.extend(extension_exports(&path, ext, &mut ext_idx));
            continue;
        }
        let Some(def) = ts.child_rule("Def") else {
            continue;
        };
        let public = !is_private(ts);
        let is_implicit = stat_has_keyword(ts, "implicit");
        let start = names.len();
        if let Some(dd) = def.child_rule("DefDef") {
            names.extend(
                def_export_in(&path, dd, public, is_implicit, &overloads)
                    .into_iter()
                    .flatten(),
            );
        } else if let Some(pd) = def.child_rule("PatDef") {
            names.extend(patdef_exports(&path, ts, def, pd, public));
        } else if let Some(tmpl) = def.child_rule("TmplDef") {
            collect_tmpl(
                &path,
                tmpl,
                public,
                is_implicit,
                None,
                &overloads,
                &mut given_idx,
                &mut ext_idx,
                &mut names,
                out,
            );
        }
        push_vis_meta(&mut names, start, ts);
    }
    out.push((path, names));
}

fn overloaded_defs(stats: &[&CstNode]) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut overloaded = BTreeSet::new();
    for stat in stats {
        let Some(def) = stat.child_rule("Def") else {
            continue;
        };
        let id = def
            .child_rule("DefDef")
            .and_then(|dd| dd.child_rule("Id"))
            .or_else(|| {
                let tmpl = def.child_rule("TmplDef")?;
                if has_kw(tmpl, "trait") {
                    return None;
                }
                tmpl.child_rule("ClassDef")?.child_rule("Id")
            });
        if let Some(id) = id {
            let name = node_id_text(id);
            if !seen.insert(name.clone()) {
                overloaded.insert(name);
            }
        }
    }
    overloaded
}

const OVERLOAD_SUFFIX: &str = "__1overload_";
const OVERLOAD_EXPORT: &str = "$overload:";

/// What tells the definition `dd` from the others with its name.
pub(crate) fn overload_suffix(dd: &CstNode) -> String {
    let lists = dd
        .child_rule("DefParamClauses")
        .map(clause_sizes)
        .unwrap_or_default();
    suffix_of(&lists, explicit_parameter_types(dd))
}

fn suffix_of(lists: &[usize], params: Vec<Ty>) -> String {
    let signature = Ty::arrows(params, Ty::con("Unit")).encode();
    let lists: Vec<String> = lists.iter().map(usize::to_string).collect();
    format!("{}:{signature}", lists.join("_"))
}

fn module_overload_symbol(base: &str, suffix: &str) -> String {
    mimoid_lang_common::names::derived_symbol(base, &format!("overload_{}", symbol_part(suffix)))
}

fn def_export_in(
    module: &ModulePath,
    dd: &CstNode,
    public: bool,
    is_implicit: bool,
    overloaded: &BTreeSet<String>,
) -> Option<Vec<ExportedName>> {
    let name = dd.child_rule("Id").map(node_id_text)?;
    let base = qualified_symbol(module, &name);
    let symbol = if overloaded.contains(&name) {
        module_overload_symbol(&base, &overload_suffix(dd))
    } else {
        base
    };
    export_def_with_symbol(module, dd, public, is_implicit, name, symbol)
}

/// The name of a `def`, and for a `def` with parameters a hidden name that carries the
/// sizes of its parameter lists to the other files (ADR 0063).
fn def_export(
    module: &ModulePath,
    dd: &CstNode,
    public: bool,
    is_implicit: bool,
) -> Option<Vec<ExportedName>> {
    let name = dd.child_rule("Id").map(node_id_text)?;
    let symbol = qualified_symbol(module, &name);
    export_def_with_symbol(module, dd, public, is_implicit, name, symbol)
}

fn export_def_with_symbol(
    module: &ModulePath,
    dd: &CstNode,
    public: bool,
    is_implicit: bool,
    name: String,
    symbol: String,
) -> Option<Vec<ExportedName>> {
    let params = dd.child_rule("DefParamClauses");
    let lists = params.map(|p| ExportedName {
        name: format!(
            "{LISTS_PREFIX}{}:{name}",
            clause_sizes(p)
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ),
        symbol: symbol.clone(),
        kind: NameKind::Value,
        public: false,
    });
    let explicit_arity = params.map_or(0, |p| extract_def_params(p).len());
    let kind = if params.is_some() && explicit_arity > 0 {
        NameKind::Function {
            arity: explicit_arity,
        }
    } else if params.is_some() {
        NameKind::Function { arity: 0 }
    } else {
        NameKind::Value
    };
    let mut out = vec![ExportedName {
        symbol: symbol.clone(),
        name: name.clone(),
        kind,
        public,
    }];
    // The common interface keeps one ordinary export per source name and kind.
    // Keep the individual overloads in symbol-keyed exports as well.
    if symbol.contains(OVERLOAD_SUFFIX) {
        out.push(ExportedName {
            name: format!("{OVERLOAD_EXPORT}{symbol}"),
            ..out[0].clone()
        });
    }
    out.extend(lists);
    if let Some(sig) = extract_def_sig_meta(&symbol, dd, &BTreeSet::new()) {
        if is_implicit {
            out.push(
                ImplicitCandidate {
                    symbol,
                    module_path: module.clone(),
                    name,
                    is_given: false,
                    is_val: explicit_arity == 0 && sig.implicit_params.is_empty(),
                    type_params: sig.type_params.clone(),
                    context: sig.implicit_params.clone(),
                    result_ty: sig.return_ty.clone(),
                }
                .to_exported(),
            );
        }
        out.push(sig.to_exported());
    }
    Some(out)
}

/// The prefix of the hidden names that carry the parameter lists of a `def` (ADR 0063):
/// `%lists:<size>,<size>,...:<name>`.
const LISTS_PREFIX: &str = "%lists:";

/// The parameter lists of the `def`s of all inputs, by symbol (ADR 0063).
fn env_param_lists(env: &NameEnv) -> BTreeMap<String, Vec<usize>> {
    env.modules
        .values()
        .flat_map(|m| m.names.iter())
        .filter_map(|n| {
            let (sizes, _) = n.name.strip_prefix(LISTS_PREFIX)?.split_once(':')?;
            let sizes = sizes
                .split(',')
                .filter(|t| !t.is_empty())
                .map(str::parse)
                .collect::<Result<Vec<usize>, _>>()
                .ok()?;
            Some((n.symbol.clone(), sizes))
        })
        .collect()
}

fn is_implicit_term_clause(c: &CstNode) -> bool {
    has_kw(c, "using") || has_kw(c, "implicit")
}

/// The number of explicit value parameters in each parameter list of `DefParamClauses`.
fn clause_sizes(p: &CstNode) -> Vec<usize> {
    p.child_rules("DefTermClause")
        .into_iter()
        .filter(|c| !is_implicit_term_clause(c))
        .map(|c| c.find_all("DefTermParam").len())
        .collect()
}

/// The parameter lists of the `def`s among the top statements `stats` of `module`, and of
/// the modules nested in them, by symbol (ADR 0063). It walks the statements as
/// [`collect_stats`] does.
fn collect_param_lists(
    module: &ModulePath,
    stats: &[&CstNode],
    out: &mut BTreeMap<String, Vec<usize>>,
) {
    for stat in stats {
        if let Some(pkg) = stat.child_rule("Packaging") {
            if let Some(obj) = pkg.child_rule("ObjectDef") {
                object_param_lists(module, obj, out);
            } else if let Some((path, body)) = packaging_block(module, pkg) {
                collect_param_lists(&path, &body, out);
            }
        } else if let Some(def) = stat.child_rule("Def") {
            def_param_lists(module, def, out);
        }
    }
}

fn object_param_lists(module: &ModulePath, obj: &CstNode, out: &mut BTreeMap<String, Vec<usize>>) {
    let Some(name) = obj.child_rule("Id").map(node_id_text) else {
        return;
    };
    let path = module.child(&name);
    for ts in template_stats(obj) {
        if let Some(def) = ts.child_rule("Def") {
            def_param_lists(&path, def, out);
        }
    }
}

fn def_param_lists(module: &ModulePath, def: &CstNode, out: &mut BTreeMap<String, Vec<usize>>) {
    if let Some(dd) = def.child_rule("DefDef") {
        if let Some(name) = dd.child_rule("Id").map(node_id_text)
            && let Some(p) = dd.child_rule("DefParamClauses")
        {
            out.insert(qualified_symbol(module, &name), clause_sizes(p));
        }
    } else if let Some(obj) = def
        .child_rule("TmplDef")
        .and_then(|t| t.child_rule("ObjectDef"))
    {
        object_param_lists(module, obj, out);
    }
}

/// Error message for a CST node that the lowering of an expression does not know (ADR 0063):
/// `<line>:<column>: unsupported expression `<rule>``. The CLI prefixes it with `<file>:`.
fn unsupported_jdk_symbol(node: &CstNode, name: &str) -> String {
    format!(
        "{}:{}: unsupported stdlib or jdk symbol `{name}`",
        node.span.start.line, node.span.start.column
    )
}

fn unsupported_macro(node: &CstNode, what: &str) -> String {
    format!(
        "{}:{}: unsupported macro construct `{what}`",
        node.span.start.line, node.span.start.column
    )
}

fn strip_root_prefix(parts: &[String]) -> &[String] {
    match parts.first().map(String::as_str) {
        Some("_root_") => &parts[1..],
        _ => parts,
    }
}

fn is_macro_path(parts: &[String]) -> bool {
    let p = strip_root_prefix(parts);
    matches!(
        p.first().map(String::as_str),
        Some("scala") if matches!(p.get(1).map(String::as_str), Some("quoted" | "compiletime"))
    ) || matches!(
        p.first().map(String::as_str),
        Some("quoted" | "compiletime")
    )
}

fn strip_metas(ty: &Ty) -> Ty {
    match ty {
        Ty::Meta(_) => Ty::Undetermined,
        Ty::App(f, a) => Ty::app(strip_metas(f), strip_metas(a)),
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
            dom: Box::new(strip_metas(dom)),
            cod: Box::new(strip_metas(cod)),
        },
        other => other.clone(),
    }
}

fn strip_vars_and_metas(ty: &Ty) -> Ty {
    match ty {
        Ty::Meta(_) | Ty::Var(_) => Ty::Undetermined,
        Ty::App(f, a) => Ty::app(strip_vars_and_metas(f), strip_vars_and_metas(a)),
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
            dom: Box::new(strip_vars_and_metas(dom)),
            cod: Box::new(strip_vars_and_metas(cod)),
        },
        other => other.clone(),
    }
}

fn unsupported_operator(node: &CstNode, op: &str) -> String {
    format!(
        "{}:{}: unsupported operator `{op}`",
        node.span.start.line, node.span.start.column
    )
}

/// Whether a symbol of the grammar between the rules of `node` contains `text`. The parser
/// joins neighbouring symbols to one token: `()`, `_:`, `.match`.
pub(crate) fn has_symbol(node: &CstNode, text: &str) -> bool {
    node.children
        .iter()
        .any(|c| c.is_token && c.text.contains(text))
}

/// Whether the `ParamType` `node` takes its argument by name (ADR 0298).
pub(crate) fn is_by_name(node: &CstNode) -> bool {
    has_symbol(node, "=>") || has_symbol(node, "\u{21D2}")
}

/// The text of the type of the values of the `ParamType` `node`.
fn param_type_text(node: &CstNode) -> String {
    let text = node.collect_text();
    let text = text.trim();
    let value = text
        .strip_prefix("=>")
        .or_else(|| text.strip_prefix('\u{21D2}'));
    value.unwrap_or(text).to_owned()
}

/// The first parameter that takes its argument by name in a form without a lowering: in a function
/// type, a `case class`, an `enum`, a `using` clause or the receiver of an `extension`.
fn by_name_param(node: &CstNode) -> Option<&CstNode> {
    match node.kind.as_str() {
        "FunArgType" if is_by_name(node) || has_symbol(node, "->") => return Some(node),
        "ParamType" if has_symbol(node, "->") => return Some(node),
        _ => {}
    }
    let named = |n: &CstNode, rule: &str| {
        let params = n.find_all(rule).into_iter();
        let mut types = params.filter_map(|p| p.child_rule("Param")?.child_rule("ParamType"));
        types.any(is_by_name)
    };
    let is_other = match node.kind.as_str() {
        "TmplDef" if has_kw(node, "case") => node
            .child_rule("ClassDef")
            .and_then(|c| c.child_rule("ClassConstr"))
            .is_some_and(|c| named(c, "ClsParam")),
        "EnumDef" => named(node, "ClsParam"),
        "ClsParamClause" => is_implicit_term_clause(node) && named(node, "ClsParam"),
        "DefTermClause" => is_implicit_term_clause(node) && named(node, "DefTermParam"),
        "Extension" => (node.child_rule("DefTermParam"))
            .and_then(|p| p.child_rule("Param")?.child_rule("ParamType"))
            .is_some_and(is_by_name),
        _ => false,
    };
    if is_other {
        return node
            .find_all("ParamType")
            .into_iter()
            .find(|p| is_by_name(p));
    }
    node.children.iter().find_map(by_name_param)
}

/// The library types without a class that carries their methods at run time.
fn is_library_class(symbol: &str) -> bool {
    matches!(
        symbol,
        "scala__collection__immutable__List" | "scala__Option"
    )
}

/// The name of the type of a value in messages, if it is known.
fn type_name(te: &TypedExpr) -> Option<String> {
    if let Some(class) = &te.class_sym {
        return Some(class.rsplit("__").next().unwrap_or(class).to_owned());
    }
    if te.is_fn {
        return Some("Function".to_owned());
    }
    if let Some(head) = te.ty.head_con() {
        return Some(head.to_owned());
    }
    let form = [
        (te.is_str, "String"),
        (te.is_float, "Double"),
        (te.is_array, "Array"),
    ];
    form.iter()
        .find(|(is, _)| *is)
        .map(|(_, name)| (*name).to_owned())
}

/// The type of a value whose members are those of the library: an extension method, or a member
/// that the lowering knows. No such value is an instance.
fn library_type_name(te: &TypedExpr) -> Option<String> {
    let name = type_name(te)?;
    let known = match &te.class_sym {
        Some(class) => is_library_class(class),
        None => {
            is_primitive_type(&Ty::Con(name.clone()))
                || matches!(
                    name.as_str(),
                    "Array" | "List" | "Option" | "Function" | "StringBuilder"
                )
        }
    };
    known.then_some(name)
}

/// Whether a value is known not to be a number, a character or a boolean.
fn is_not_scalar(te: &TypedExpr) -> bool {
    te.class_sym.is_some()
        || library_type_name(te).is_some_and(|n| n == "String" || !is_primitive_type(&Ty::Con(n)))
}

/// The value of the item of an argument list, or the item if a part of it would be lost: the
/// name of a named argument, the `*` of a sequence of arguments, a postfix operator.
fn value_in_parens(item: &CstNode) -> Result<&CstNode, &CstNode> {
    if item.child_rule("Id").is_some() || has_symbol(item, "*") {
        return Err(item);
    }
    if let Some(e) = item.child_rule("Expr") {
        return Ok(e);
    }
    // `e: T`: a type does not change the value.
    item.child_rule("PostfixExpr")
        .filter(|pf| pf.child_rule("Id").is_none())
        .and_then(|pf| pf.child_rule("InfixExpr"))
        .ok_or(item)
}

/// The first named argument (`f(a = 1)`) of a call. The grammar reads it as an assignment.
fn named_argument(args: &CstNode) -> Option<&CstNode> {
    args.child_rules("ExprInParens").into_iter().find(|item| {
        item.child_rule("Expr")
            .and_then(|e| e.child_rule("Expr1"))
            .is_some_and(|e| {
                e.child_rule("PostfixExpr").is_some() && e.child_rule("Body").is_some()
            })
    })
}

/// The name and the value of the named argument `item`.
pub(crate) fn named_value(item: &CstNode) -> Option<(String, &CstNode)> {
    let e = item.child_rule("Expr")?.child_rule("Expr1")?;
    let body = e.child_rule("Body")?;
    let name = e.child_rule("PostfixExpr")?.collect_text();
    let name = name.trim().trim_matches('`').to_owned();
    Some((name, body))
}

/// The class of `C.this`.
pub(crate) fn qualified_this(sr: &CstNode) -> Option<String> {
    let text = sr.collect_text();
    let class = text.trim().strip_suffix("this")?.trim_end();
    Some(class.strip_suffix('.')?.trim_end().to_owned())
}

/// The key in the types of variables for a captured variable: the field `name` of `owner`.
fn captured_ty_key(owner: &str, name: &str) -> String {
    format!("{owner}.{name}")
}

/// The name in the environment for the instance of a class. A class inside the methods of
/// another captures it as it captures the locals.
fn this_of(class: &str) -> String {
    format!("_this_of_{class}")
}

/// Error message for the left side of an assignment that the lowering does not know.
fn unsupported_assign_target(node: &CstNode) -> String {
    format!(
        "{}:{}: unsupported assignment target `{}`",
        node.span.start.line,
        node.span.start.column,
        node.collect_text().trim()
    )
}

/// The text of the code for `e(i) = v` whose meaning the type of `e` decides.
fn stop_at_unknown(node: &CstNode) -> String {
    let at = &node.span.start;
    format!(
        "{}:{}: cannot determine the type for `update`",
        at.line, at.column
    )
}

/// `op=` of the Scala specification: it ends with `=`, does not start with it, and is not a
/// comparison.
pub(crate) fn is_assign_op(op: &str) -> bool {
    op.ends_with('=') && !op.starts_with('=') && !matches!(op, "<=" | ">=" | "!=")
}

fn field_of<'a>(m: &'a ScalaClassMeta, name: &str) -> Option<&'a ClassFieldMeta> {
    m.ctor_params
        .iter()
        .chain(&m.body_fields)
        .find(|f| f.name == name)
}

fn bind_all(lets: Vec<(String, FrontendExpr)>, body: FrontendExpr) -> FrontendExpr {
    lets.into_iter()
        .rev()
        .fold(body, |acc, (name, value)| let_in(name, value, acc))
}

fn is_primitive_type(ty: &Ty) -> bool {
    matches!(
        ty.head_con(),
        Some(
            "Int" | "Long" | "Short" | "Byte" | "Char" | "Boolean" | "Double" | "Float" | "String"
        )
    )
}

fn replace_head_con(ty: Ty, new_head: &str) -> Ty {
    match ty {
        Ty::Con(_) => Ty::Con(new_head.to_owned()),
        Ty::App(head, arg) => Ty::app(replace_head_con(*head, new_head), *arg),
        other => other,
    }
}

/// The type of a field: the type that is written, or the type of the literal it starts with.
fn field_type_text(ty_txt: &str, body: Option<&CstNode>) -> String {
    if !ty_txt.trim().is_empty() {
        return ty_txt.trim().to_owned();
    }
    let Some(body) = body else {
        return String::new();
    };
    let text = body.collect_text();
    if let Some(rest) = text.trim().strip_prefix("new")
        && let Some(nb) = body.find_all("NewBody").first()
        && nb.collect_text().trim() == rest.trim()
        && nb.child_rule("TemplateBody").is_none()
    {
        return nb
            .child_rule("ConstrApp")
            .and_then(|ca| ca.child_rule("SimpleType1"))
            .map(|t| t.collect_text().trim().to_owned())
            .unwrap_or_default();
    }
    body.find_all("Literal")
        .into_iter()
        .find(|lit| lit.collect_text().trim() == text.trim())
        .and_then(|lit| {
            if lit.child_rule("InterpolatedString").is_some() {
                return Some("String".to_owned());
            }
            let ty = lower_literal(lit).ok()?.ty;
            ty.head_con().map(ToOwned::to_owned)
        })
        .unwrap_or_default()
}

/// The constructor, its tag and the number of its fields, the index of the field, and whether the
/// field holds a `Ref`.
type FieldAccessor = (String, u32, usize, usize, bool);

/// The place that an assignment writes to.
enum AssignTo {
    /// A `Ref`.
    Cell(FrontendExpr),
    /// The `var` field, or the `name_=` method, of an instance or of one of the `case class`es.
    Field(FrontendExpr, String, Vec<Layout>),
    /// The `var` of a file or of an `object`.
    TopLevel(String),
    Element(FrontendExpr, FrontendExpr),
    /// `update` of an instance, with the arguments before the value.
    Update(TypedExpr, Vec<TypedExpr>),
    /// An element of a value that can be an array or an instance: the program stops there.
    Unknown,
}

struct AssignPlace {
    /// The receiver and the arguments, which run once and before the right side.
    lets: Vec<(String, FrontendExpr)>,
    to: AssignTo,
    /// The value before the assignment.
    current: TypedExpr,
}

fn ctor_export(name: String, symbol: String, arity: usize, public: bool) -> ExportedName {
    ExportedName {
        name,
        kind: NameKind::Constructor {
            tag: ctor_hash(&symbol),
            arity,
        },
        symbol,
        public,
    }
}

pub(crate) fn patdef_bound_names(pd: &CstNode) -> Vec<String> {
    if let Some(ids) = pd.child_rule("Ids") {
        return ids
            .child_rules("Id")
            .into_iter()
            .map(node_id_text)
            .collect();
    }
    if let Some(p2) = pd.child_rule("Pattern2") {
        let mut names = Vec::new();
        collect_pattern_vars(p2, &mut names);
        return names;
    }
    Vec::new()
}

fn patdef_exports(
    module: &ModulePath,
    stat: &CstNode,
    def: &CstNode,
    pd: &CstNode,
    public: bool,
) -> Vec<ExportedName> {
    let val_kind = if stat_has_keyword(def, "var") {
        ScalaValKind::Var
    } else if stat_has_keyword(stat, "lazy") {
        ScalaValKind::LazyVal
    } else {
        ScalaValKind::Val
    };
    let is_implicit = stat_has_keyword(stat, "implicit");
    let ty_txt = pd
        .child_rule("Type")
        .map(|t| t.collect_text())
        .unwrap_or_default();
    let res_ty = pd
        .child_rule("Type")
        .map(|t| parse_scala_type(t, &BTreeSet::new()))
        .unwrap_or(Ty::Undetermined);
    let is_float = is_float_type_text(&ty_txt);
    let is_arr = ty_txt.contains("Array[");
    let is_str = ty_txt.trim() == "String";
    let mut out = Vec::new();
    for name in patdef_bound_names(pd) {
        let sym = qualified_symbol(module, &name);
        out.push(ExportedName {
            name: name.clone(),
            symbol: sym.clone(),
            kind: NameKind::Value,
            public,
        });
        out.push(ExportedName {
            name: format!("{VAL_META_PREFIX}{sym}"),
            symbol: val_kind.encode(is_float, is_arr, is_str),
            kind: NameKind::Value,
            public: false,
        });
        if matches!(
            res_ty.head_con(),
            Some("Pattern" | "java.util.regex.Pattern" | "Matcher" | "java.util.regex.Matcher")
        ) {
            out.push(
                DefSigMeta {
                    symbol: sym.clone(),
                    type_params: Vec::new(),
                    explicit_params: Vec::new(),
                    implicit_params: Vec::new(),
                    return_ty: res_ty.clone(),
                }
                .to_exported(),
            );
        }
        if is_implicit {
            out.push(
                ImplicitCandidate {
                    symbol: sym,
                    module_path: module.clone(),
                    name,
                    is_given: false,
                    is_val: true,
                    type_params: Vec::new(),
                    context: Vec::new(),
                    result_ty: res_ty.clone(),
                }
                .to_exported(),
            );
        }
    }
    out
}

pub(crate) struct GivenInfo {
    pub(crate) name: String,
    pub(crate) type_params: Vec<String>,
    context: Vec<(String, Ty)>,
    result_ty: Ty,
}

pub(crate) fn extract_given_info(_module: &ModulePath, gd: &CstNode, idx: usize) -> GivenInfo {
    let mut name_opt: Option<String> = None;
    let mut type_params = Vec::new();
    let mut context = Vec::new();
    if let Some(gh) = gd.child_rule("GivenHead") {
        if let Some(id) = gh.child_rule("Id") {
            name_opt = Some(node_id_text(id));
        }
        if let Some(tpc) = gh.child_rule("DefTypeParamClause") {
            let (tps, bounds) = extract_type_params_and_bounds(tpc);
            type_params.extend(tps);
            context.extend(bounds);
        }
        let tp_set: BTreeSet<String> = type_params.iter().cloned().collect();
        for clause in gh
            .child_rules("DefTermClause")
            .into_iter()
            .chain(gh.child_rules("DefParamClause"))
        {
            extract_clause_params_into(clause, &tp_set, &mut context);
        }
    }
    let mut tp_set: BTreeSet<String> = type_params.iter().cloned().collect();
    let mut result_ty = Ty::Undetermined;
    if let Some(gt) = gd.child_rule("GivenTail")
        && let Some(gs) = gt.child_rule("GivenSig")
    {
        for gc in gs.child_rules("GivenConditional") {
            if let Some(tpc) = gc.child_rule("DefTypeParamClause") {
                let (tps, bounds) = extract_type_params_and_bounds(tpc);
                type_params.extend(tps);
                tp_set.extend(type_params.iter().cloned());
                context.extend(bounds);
            } else {
                extract_clause_params_into(gc, &tp_set, &mut context);
            }
        }
        if let Some(gi) = gs.child_rule("GivenImpl") {
            if let Some(cas) = gi.child_rule("ConstrApps")
                && let Some(ca) = cas.child_rule("ConstrApp")
                && let Some(st1) = ca.child_rule("SimpleType1")
            {
                result_ty = parse_scala_type(st1, &tp_set);
            } else if let Some(gt_n) = gi.child_rule("GivenType") {
                result_ty = parse_scala_type(gt_n, &tp_set);
            }
        }
    }
    let name = name_opt.unwrap_or_else(|| format!("_given_{idx}"));
    GivenInfo {
        name,
        type_params,
        context,
        result_ty,
    }
}

fn extract_clause_params_into(
    node: &CstNode,
    tp_set: &BTreeSet<String>,
    out: &mut Vec<(String, Ty)>,
) {
    let params = node.find_all("DefTermParam");
    if !params.is_empty() {
        for dp in params {
            if let Some(p) = dp.child_rule("Param")
                && let Some(id) = p.child_rule("Id")
            {
                let ty = p
                    .child_rule("ParamType")
                    .map(|pt| parse_scala_type(pt, tp_set))
                    .unwrap_or(Ty::Undetermined);
                out.push((node_id_text(id), ty));
            }
        }
        return;
    }
    let cls_params = node.find_all("ClsParam");
    if !cls_params.is_empty() {
        for cp in cls_params {
            if let Some(p) = cp.child_rule("Param")
                && let Some(id) = p.child_rule("Id")
            {
                let ty = p
                    .child_rule("ParamType")
                    .map(|pt| parse_scala_type(pt, tp_set))
                    .unwrap_or(Ty::Undetermined);
                out.push((node_id_text(id), ty));
            }
        }
        return;
    }
    if let Some(fat) = node.child_rule("FunArgTypes") {
        for (i, item) in fat.child_rules("FunArgType").into_iter().enumerate() {
            let ty = item
                .child_rule("Type")
                .map(|t| parse_scala_type(t, tp_set))
                .unwrap_or(Ty::Undetermined);
            out.push((format!("_ev_anon_{}_{i}", out.len()), ty));
        }
    } else if let Some(gt) = node.child_rule("GivenType") {
        out.push((
            format!("_ev_cond_{}", out.len()),
            parse_scala_type(gt, tp_set),
        ));
    }
}

fn extract_first_cls_param_ty(cd: &CstNode) -> Option<Ty> {
    let cc = cd.child_rule("ClassConstr")?;
    let cp = cc.find_all("ClsParam").into_iter().next()?;
    let pt = cp.child_rule("Param")?.child_rule("ParamType")?;
    Some(parse_scala_type(pt, &BTreeSet::new()))
}

fn extract_def_sig_meta(
    symbol: &str,
    dd: &CstNode,
    enclosing_tps: &BTreeSet<String>,
) -> Option<DefSigMeta> {
    let mut type_params = Vec::new();
    let mut implicit_params = Vec::new();
    let mut explicit_params = Vec::new();
    if let Some(dpc) = dd.child_rule("DefParamClauses") {
        if let Some(tpc) = dpc.child_rule("DefTypeParamClause") {
            let (tps, bounds) = extract_type_params_and_bounds(tpc);
            type_params = tps;
            for (_, ty) in bounds {
                implicit_params.push(ty);
            }
        }
        let mut tp_set: BTreeSet<String> = enclosing_tps.clone();
        tp_set.extend(type_params.iter().cloned());
        for clause in dpc.child_rules("DefTermClause") {
            if is_implicit_term_clause(clause) {
                let mut tmp = Vec::new();
                extract_clause_params_into(clause, &tp_set, &mut tmp);
                implicit_params.extend(tmp.into_iter().map(|(_, ty)| ty));
            } else {
                for dp in clause.find_all("DefTermParam") {
                    if let Some(p) = dp.child_rule("Param") {
                        let ty = p
                            .child_rule("ParamType")
                            .map(|pt| parse_scala_type(pt, &tp_set))
                            .unwrap_or(Ty::Undetermined);
                        explicit_params.push(ty);
                    }
                }
            }
        }
    }
    let mut tp_set: BTreeSet<String> = enclosing_tps.clone();
    tp_set.extend(type_params.iter().cloned());
    let return_ty = dd
        .child_rule("Type")
        .map(|t| parse_scala_type(t, &tp_set))
        .unwrap_or(Ty::Undetermined);
    Some(DefSigMeta {
        symbol: symbol.to_owned(),
        type_params,
        explicit_params,
        implicit_params,
        return_ty,
    })
}

pub(crate) fn extract_def_implicit_params(dd: &CstNode) -> Vec<(String, Ty, bool, bool)> {
    let mut out = Vec::new();
    let Some(dpc) = dd.child_rule("DefParamClauses") else {
        return out;
    };
    let mut tp_set = BTreeSet::new();
    if let Some(tpc) = dpc.child_rule("DefTypeParamClause") {
        let (tps, bounds) = extract_type_params_and_bounds(tpc);
        tp_set.extend(tps);
        for (ev, ty) in bounds {
            out.push((ev, ty, false, false));
        }
    }
    for clause in dpc.child_rules("DefTermClause") {
        if is_implicit_term_clause(clause) {
            let mut tmp = Vec::new();
            extract_clause_params_into(clause, &tp_set, &mut tmp);
            for (nm, ty) in tmp {
                out.push((nm, ty, false, false));
            }
        }
    }
    out
}

pub(crate) fn extension_methods_of(ext: &CstNode) -> Vec<&CstNode> {
    let mut out = Vec::new();
    let Some(em_root) = ext.child_rule("ExtMethods") else {
        return out;
    };
    for em in em_root.find_all("ExtMethod") {
        if let Some(dd) = em.child_rule("DefDef") {
            out.push(dd);
        }
    }
    out
}

fn extension_exports(module: &ModulePath, ext: &CstNode, ext_idx: &mut usize) -> Vec<ExportedName> {
    let mut type_params = Vec::new();
    if let Some(tpc) = ext.child_rule("DefTypeParamClause") {
        let (tps, _) = extract_type_params_and_bounds(tpc);
        type_params.extend(tps);
    }
    let tp_set: BTreeSet<String> = type_params.iter().cloned().collect();
    let mut recv_ty = Ty::Undetermined;
    if let Some(dp) = ext.child_rule("DefTermParam")
        && let Some(p) = dp.child_rule("Param")
        && let Some(pt) = p.child_rule("ParamType")
    {
        recv_ty = parse_scala_type(pt, &tp_set);
    }
    let mut out = Vec::new();
    for dd in extension_methods_of(ext) {
        let Some(mname) = dd.child_rule("Id").map(node_id_text) else {
            continue;
        };
        let target_sym = qualified_symbol(module, &format!("_ext_{}_{mname}", *ext_idx));
        let tag = format!("{target_sym}_{}", *ext_idx);
        *ext_idx += 1;
        let sig = extract_def_sig_meta(&target_sym, dd, &tp_set);
        let (value_params, return_ty, mut m_tps, m_imps) = match sig {
            Some(s) => (
                s.explicit_params,
                s.return_ty,
                s.type_params,
                s.implicit_params,
            ),
            None => (Vec::new(), Ty::Undetermined, Vec::new(), Vec::new()),
        };
        let mut all_tps = type_params.clone();
        all_tps.append(&mut m_tps);
        out.push(
            ExtensionCandidate {
                method_name: mname,
                target_symbol: target_sym,
                module_path: module.clone(),
                type_params: all_tps,
                receiver_ty: recv_ty.clone(),
                leading_implicits: Vec::new(),
                trailing_implicits: m_imps,
                value_params,
                return_ty,
                via_wrapper_ctor: None,
            }
            .to_exported(&tag),
        );
    }
    out
}

fn extract_cls_params_meta(cd: &CstNode) -> Vec<ClassFieldMeta> {
    let mut out = Vec::new();
    let Some(cc) = cd.child_rule("ClassConstr") else {
        return out;
    };
    for cp in cc.find_all("ClsParam") {
        if let Some(p) = cp.child_rule("Param")
            && let Some(id) = p.child_rule("Id")
        {
            let written = p.child_rule("ParamType");
            let ty_txt = written.map(param_type_text).unwrap_or_default();
            let is_var = has_kw(cp, "var");
            out.push(ClassFieldMeta {
                name: node_id_text(id),
                is_var,
                is_lazy: false,
                is_float: is_float_type_text(&ty_txt),
                is_array: ty_txt.contains("Array["),
                is_str: ty_txt.trim() == "String",
                has_init: true,
                has_default: p.child_rule("Expr").is_some(),
                ty: match written {
                    Some(pt) if is_by_name(pt) => format!("{BY_NAME}{ty_txt}"),
                    _ => field_type_text(&ty_txt, None),
                },
            });
        }
    }
    out
}

/// Whether `dd` has one parameter, which is an `Any`.
fn takes_any(dd: &CstNode) -> bool {
    let types =
        (dd.child_rule("DefParamClauses")).map_or_else(Vec::new, |c| c.find_all("ParamType"));
    let [ty] = &types[..] else {
        return false;
    };
    let ty = ty.collect_text();
    matches!(
        ty.trim().trim_start_matches("scala."),
        "Any" | "AnyRef" | "Object" | "Matchable"
    )
}

fn collect_template_members(
    tstats: &[&CstNode],
) -> (Vec<ClassFieldMeta>, Vec<ClassMethodMeta>, bool) {
    let mut body_fields = Vec::new();
    let mut methods = Vec::new();
    let mut has_body_defs = false;
    for ts in tstats {
        if ts.child_rule("EnumCase").is_some()
            || ts.child_rule("Import").is_some()
            || ts.child_rule("EndMarker").is_some()
        {
            continue;
        }
        has_body_defs = true;
        let Some(def) = ts.child_rule("Def") else {
            continue;
        };
        if let Some(pd) = def.child_rule("PatDef") {
            let is_var = stat_has_keyword(def, "var");
            let is_lazy = stat_has_keyword(ts, "lazy");
            let has_init = pd.child_rule("Body").is_some();
            let ty_txt = pd
                .child_rule("Type")
                .map(|t| t.collect_text())
                .unwrap_or_default();
            for fname in patdef_bound_names(pd) {
                body_fields.push(ClassFieldMeta {
                    name: fname,
                    is_var,
                    is_lazy,
                    is_float: is_float_type_text(&ty_txt),
                    is_array: ty_txt.contains("Array["),
                    is_str: ty_txt.trim() == "String",
                    has_init,
                    has_default: false,
                    ty: field_type_text(&ty_txt, pd.child_rule("Body")),
                });
            }
        } else if let Some(dd) = def.child_rule("DefDef") {
            if has_kw(dd, "this") {
                continue;
            }
            if let Some(id) = dd.child_rule("Id") {
                let name = node_id_text(id);
                let arity = dd
                    .child_rule("DefParamClauses")
                    .map(|p| extract_def_params(p).len())
                    .unwrap_or(0);
                let param_lists = dd
                    .child_rule("DefParamClauses")
                    .map(clause_sizes)
                    .unwrap_or_default();
                let is_abstract = dd.child_rule("Body").is_none();
                let ty_txt = dd
                    .child_rule("Type")
                    .map(|t| t.collect_text())
                    .unwrap_or_default();
                let ret_float = is_float_type_text(&ty_txt);
                methods.push(ClassMethodMeta {
                    name,
                    arity,
                    is_abstract,
                    ret_float,
                    ret_class: None,
                    param_lists,
                    param_types: explicit_parameter_types(dd),
                    ret_ty: ty_txt.trim().to_owned(),
                    takes_any: takes_any(dd),
                });
            }
        }
    }
    (body_fields, methods, has_body_defs)
}

fn auxiliary_defs<'a>(stats: &[&'a CstNode]) -> impl Iterator<Item = &'a CstNode> + use<'a> {
    stats
        .iter()
        .filter_map(|stat| {
            let definition = stat.child_rule("Def")?.child_rule("DefDef")?;
            has_kw(definition, "this").then_some(definition)
        })
        .collect::<Vec<_>>()
        .into_iter()
}

fn explicit_parameter_types(definition: &CstNode) -> Vec<Ty> {
    let vars = type_params_of(definition).into_iter().collect();
    definition
        .child_rule("DefParamClauses")
        .map(explicit_params)
        .unwrap_or_default()
        .iter()
        .map(|p| {
            p.child_rule("ParamType")
                .map(|n| parse_scala_type(n, &vars))
                .unwrap_or(Ty::Undetermined)
        })
        .collect()
}

fn overloaded_name(meta: &ScalaClassMeta, method: &ClassMethodMeta) -> String {
    if meta
        .methods
        .iter()
        .filter(|m| m.name == method.name)
        .count()
        < 2
    {
        return method.name.clone();
    }
    let signature = Ty::arrows(method.param_types.clone(), Ty::con("Unit")).encode();
    let lists = method
        .param_lists
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join("_");
    let suffix = symbol_part(&format!("overload_{lists}_{signature}"));
    mimoid_lang_common::names::derived_symbol(&method.name, &suffix)
}

fn declared_method_name(
    meta: &ScalaClassMeta,
    name: &str,
    definition: &CstNode,
) -> Result<String, String> {
    let mut candidates = meta.methods.iter().filter(|m| m.name == name);
    let Some(first) = candidates.next() else {
        return Ok(name.to_owned());
    };
    if candidates.next().is_none() {
        return Ok(first.name.clone());
    }
    let param_types = explicit_parameter_types(definition);
    let lists = definition
        .child_rule("DefParamClauses")
        .map(clause_sizes)
        .unwrap_or_default();
    let mut matching = meta
        .methods
        .iter()
        .filter(|m| m.name == name && m.param_types == param_types && m.param_lists == lists);
    let Some(method) = matching.next() else {
        return Err(unsupported_declaration(definition));
    };
    if matching.next().is_some() {
        return Err(unsupported_declaration(definition));
    }
    Ok(overloaded_name(meta, method))
}

/// The parts of the constructor `def this`: the call `this(…)`, its arguments, and the statements
/// after it. `None` for another form.
pub(crate) fn auxiliary_body(definition: &CstNode) -> Option<(&CstNode, &CstNode, Vec<&CstNode>)> {
    let body = definition
        .child_rule("Body")
        .or_else(|| definition.child_rule("ConstrBlock"))?;
    let block = if let Some(indent) = body.child_rule("IndentBlock") {
        indent.child_rule("Block")
    } else if body.collect_text().trim_start().starts_with('{') {
        body.find_first("BraceStats")
            .and_then(|b| b.child_rule("Block"))
    } else {
        None
    };
    let mut stats = Vec::new();
    if let Some(block) = block {
        collect_list_nodes(block, "BlockStat", "BlockMore", "Block", &mut stats);
    }
    let first = match stats.first() {
        Some(stat) => stat.child_rule("Expr"),
        None => body.child_rule("Expr"),
    }?;
    let delegate = first.find_first("SimpleExpr")?;
    let callee = delegate
        .child_rule("SimpleExpr0")
        .and_then(|head| head.child_rule("SimpleRef"))?;
    let tails = delegate.child_rules("SimpleExprTail");
    let [tail] = tails.as_slice() else {
        return None;
    };
    if callee.collect_text().trim() != "this"
        || delegate.collect_text().trim() != first.collect_text().trim()
    {
        return None;
    }
    let list = tail
        .child_rule("ArgumentExprs")
        .and_then(|args| args.child_rule("ParArgumentExprs"))?;
    Some((delegate, list, stats.split_off(stats.len().min(1))))
}

pub(crate) fn auxiliary_symbol(class: &str, index: usize) -> String {
    mimoid_lang_common::names::derived_symbol(class, &format!("auxCtor{index}"))
}

/// The one of `candidates` that the inference found for a call of `name`, where `suffix` tells them
/// apart. `None` if the inference did not see the call.
fn found_overload<T>(
    found: Option<Overload>,
    mut candidates: impl Iterator<Item = T>,
    suffix: impl Fn(&T) -> String,
    name: &str,
    node: &CstNode,
) -> Result<Option<T>, String> {
    let start = node.span.start;
    let at = |why| Err(format!("{}:{}: {why} `{name}`", start.line, start.column));
    match found {
        None => Ok(None),
        Some(Overload::Chosen(chosen)) => Ok(candidates.find(|c| suffix(c) == chosen)),
        Some(Overload::Missing) => at("no overload of"),
        Some(Overload::Ambiguous) => at("ambiguous name"),
    }
}

fn overload_argument_type(value: &TypedExpr) -> Ty {
    let inferred = value.known_type();
    if inferred != Ty::Undetermined {
        return inferred;
    }
    if value.ty != Ty::Undetermined {
        return value.ty.clone();
    }
    match value.expr {
        FrontendExpr::IntLit(n) if i32::try_from(n).is_ok() => Ty::con("Int"),
        FrontendExpr::IntLit(_) => Ty::con("Long"),
        _ => Ty::Undetermined,
    }
}

fn build_class_meta(
    module: &ModulePath,
    symbol: &str,
    kind: ClassKind,
    node: &CstNode,
    outer_class: Option<String>,
) -> ScalaClassMeta {
    let parent_refs: Vec<Vec<String>> = parent_constr_apps(node)
        .into_iter()
        .map(|(_, parts)| parts)
        .collect();
    let ctor_params = if matches!(kind, ClassKind::Object) {
        Vec::new()
    } else {
        extract_cls_params_meta(node)
    };
    let tstats = template_stats(node);
    let auxiliary = auxiliary_defs(&tstats)
        .map(explicit_parameter_types)
        .collect();
    let (body_fields, methods, has_body_defs) = collect_template_members(&tstats);
    ScalaClassMeta {
        symbol: symbol.to_owned(),
        module_path: module.clone(),
        kind,
        parent_refs,
        ctor_params,
        auxiliary,
        body_fields,
        methods,
        enum_cases: Vec::new(),
        has_body_defs,
        outer_class,
    }
}

fn build_enum_meta(
    module: &ModulePath,
    symbol: &str,
    enum_path: &ModulePath,
    ed: &CstNode,
    cases: &[(String, String, Vec<String>)],
) -> ScalaClassMeta {
    let parent_refs: Vec<Vec<String>> = parent_constr_apps(ed)
        .into_iter()
        .map(|(_, parts)| parts)
        .collect();
    let ctor_params = extract_cls_params_meta(ed);
    let tstats = template_stats(ed);
    let (body_fields, methods, has_body_defs) = collect_template_members(&tstats);
    let enum_cases = cases
        .iter()
        .map(|(csym, _, fields)| (csym.clone(), ctor_hash(csym), fields.len()))
        .collect();
    let _ = enum_path;
    ScalaClassMeta {
        symbol: symbol.to_owned(),
        module_path: module.clone(),
        kind: ClassKind::Enum,
        parent_refs,
        ctor_params,
        auxiliary: Vec::new(),
        body_fields,
        methods,
        enum_cases,
        has_body_defs,
        outer_class: None,
    }
}

pub(crate) fn template_self_alias(node: &CstNode) -> Option<String> {
    let tmpl = node.child_rule("Template")?;
    let tb = tmpl.child_rule("TemplateBody")?;
    for ts in tb.child_rules("TemplateStats") {
        if let Some(st) = ts.child_rule("SelfType")
            && !has_kw(st, "this")
            && let Some(id) = st.child_rule("Id")
        {
            return Some(node_id_text(id));
        }
    }
    None
}

/// The constructor of a `class`, `case class` or `trait`: `(symbol, name, field names)`.
pub(crate) fn class_ctor(
    module: &ModulePath,
    cd: &CstNode,
) -> Option<(String, String, Vec<String>)> {
    let name = cd.child_rule("Id").map(node_id_text)?;
    let fields = cd
        .child_rule("ClassConstr")
        .map(extract_cls_param_names)
        .unwrap_or_default();
    Some((qualified_symbol(module, &name), name, fields))
}

/// The module path of an `enum` and its cases: `(symbol, name, field names)`.
pub(crate) type EnumCases = (ModulePath, Vec<(String, String, Vec<String>)>);

pub(crate) fn enum_cases(module: &ModulePath, ed: &CstNode) -> Option<EnumCases> {
    let enum_name = ed.child_rule("Id").map(node_id_text)?;
    let path = module.child(&enum_name);
    let mut cases = Vec::new();
    for ts in template_stats(ed) {
        let Some(ec) = ts.child_rule("EnumCase") else {
            continue;
        };
        if let Some(cc) = ec.child_rule("ClassConstr") {
            if let Some(name) = ec.child_rule("Id").map(node_id_text) {
                cases.push((
                    qualified_symbol(&path, &name),
                    name,
                    extract_cls_param_names(cc),
                ));
            }
        } else {
            for id in ec.child_rules("Id") {
                let name = node_id_text(id);
                cases.push((qualified_symbol(&path, &name), name, Vec::new()));
            }
        }
    }
    Some((path, cases))
}

/// One imported name or module (ADR 0052).
#[derive(Debug, Clone)]
pub(crate) enum ImportItem {
    /// `import a.b.C` (`local` = `C`), `import a.b.{C as D}` (`local` = `D`): `name` in the
    /// module `member_of` (`a.b`), and the module `target` (`a.b.C`), whichever exist.
    Named {
        local: String,
        name: String,
        member_of: Option<ModulePath>,
        target: Option<ModulePath>,
    },
    /// `import a.b.*`: every public name of `module`, except the `hidden` ones.
    Wildcard {
        module: ModulePath,
        hidden: BTreeSet<String>,
    },
}

/// Errors, functions and constructors that match-arm lowerings report back (ADR 0052 `I3`).
#[derive(Debug, Default)]
struct ArmState {
    err: RefCell<Option<String>>,
    funcs: RefCell<Vec<FrontendFunc>>,
    ctors: RefCell<Vec<(String, (u32, usize))>>,
}

fn unresolved_at(node: &CstNode, name: &str) -> String {
    format!(
        "{}:{}: unresolved name `{name}`",
        node.span.start.line, node.span.start.column
    )
}

fn ambiguous_at(node: &CstNode, name: &str) -> String {
    format!(
        "{}:{}: ambiguous name `{name}`",
        node.span.start.line, node.span.start.column
    )
}

/// The one definition among `found`, or an error when two different ones are found.
fn unique_name(
    found: Vec<ExportedName>,
    name: &str,
    node: &CstNode,
) -> Result<Option<ExportedName>, String> {
    let mut iter = found.into_iter();
    let Some(first) = iter.next() else {
        return Ok(None);
    };
    if iter.any(|n| n.symbol != first.symbol) {
        return Err(ambiguous_at(node, name));
    }
    Ok(Some(first))
}

pub(crate) fn any_kind(_: &NameKind) -> bool {
    true
}

fn is_ctor_kind(k: &NameKind) -> bool {
    matches!(k, NameKind::Constructor { .. })
}

pub(crate) fn is_value_kind(k: &NameKind) -> bool {
    matches!(k, NameKind::Function { .. } | NameKind::Value)
}

pub(crate) const OUTER_FIELD: &str = "_outer";

#[derive(Debug, Clone)]
enum Binding {
    Val {
        var: String,
        is_float: bool,
        is_array: bool,
    },
    MutCell {
        cell: String,
        is_float: bool,
        is_array: bool,
    },
    LazyVal {
        cell: String,
        init_clo: String,
        is_float: bool,
        is_array: bool,
    },
    InstanceField {
        owner_sym: String,
        name: String,
        is_var: bool,
        is_float: bool,
        is_array: bool,
        is_str: bool,
        outer_depth: usize,
    },
    InstanceMethod {
        name: String,
        ret_float: bool,
        outer_depth: usize,
    },
    OuterThis {
        class_sym: String,
        depth: usize,
    },
    LocalFn {
        sym: String,
        caps: Vec<String>,
        ret_float: bool,
    },
}

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_float: bool,
    is_array: bool,
    is_str: bool,
    is_fn: bool,
    class_sym: Option<String>,
    /// The type with the names that the program writes.
    ty: Ty,
    /// The type that the inference found, with the symbols of its classes (ADR 0305).
    full: Ty,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: false,
            is_fn: false,
            class_sym: None,
            ty: Ty::Undetermined,
            full: Ty::Undetermined,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_array: false,
            is_str: false,
            is_fn: false,
            class_sym: None,
            ty: Ty::Con("Double".to_owned()),
            full: Ty::Undetermined,
        }
    }

    fn array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
            is_str: false,
            is_fn: false,
            class_sym: None,
            ty: Ty::Con("Array".to_owned()),
            full: Ty::Undetermined,
        }
    }

    fn boolean(expr: FrontendExpr) -> Self {
        Self::scalar(expr).with_ty(Ty::Con("Boolean".to_owned()))
    }

    fn text(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: true,
            is_fn: false,
            class_sym: None,
            ty: Ty::Con("String".to_owned()),
            full: Ty::Undetermined,
        }
    }

    fn inst(expr: FrontendExpr, sym: impl Into<String>) -> Self {
        let s = sym.into();
        let ty = Ty::Con(symbol_name(&s));
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: false,
            is_fn: false,
            class_sym: Some(s),
            ty,
            full: Ty::Undetermined,
        }
    }

    fn func(expr: FrontendExpr, ty: Ty) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: false,
            is_fn: true,
            class_sym: None,
            ty,
            full: Ty::Undetermined,
        }
    }

    fn with_ty(mut self, ty: Ty) -> Self {
        self.ty = ty;
        self
    }

    /// Whether the value is known to be a string: by the form of the expression, or by the
    /// type of the variable or of the function that gives it.
    fn is_text(&self) -> bool {
        self.is_str || self.ty == Ty::Con("String".to_owned())
    }
}

type EnumMethodEntry = Vec<(String, String, u32, usize)>;
type CaseClassMethodEntry = Vec<(String, String, u32, usize, usize)>;

#[derive(Clone)]
struct PendingExtractor {
    var_name: String,
    target: ExtractorTarget,
    is_seq: bool,
    arg_pats: Vec<Pat>,
    elem_ty: Ty,
}

#[derive(Clone)]
enum ExtractorTarget {
    ModuleFn(ExportedName),
    ValueMethod {
        parts: Vec<String>,
        class_sym: String,
        method: String,
    },
}
type ValMetaEntry = (ScalaValKind, bool, bool, bool);
type PlaceholderBinding = (String, Option<String>, Ty);

/// What the clauses of `case` match.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Clauses {
    /// The exceptions of a `catch`.
    Exceptions,
    /// The values of a `match` or the arguments of a function. The flag tells that the program
    /// writes a tuple there.
    Values(bool),
}

fn is_tuple(e: &FrontendExpr) -> bool {
    matches!(e, FrontendExpr::MakeCon { tag, .. } if *tag == TAG_TUPLE2)
}

/// A lexically enclosing module: a package (or `package a { ... }` block) or an `object`.
#[derive(Debug, Clone)]
pub(crate) struct Scope {
    pub(crate) path: ModulePath,
    package: bool,
}

/// A function that can start the program.
struct EntryPoint {
    /// The name in messages, with its packages and objects.
    name: String,
    /// The function without parameters that `mimoid_entry` calls.
    symbol: String,
}

pub(crate) struct LowerCtx {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    /// `case class` field metadata: field_name -> list of `(ctor_symbol, tag, arity, index)`.
    field_accessors: BTreeMap<String, Vec<FieldAccessor>>,
    /// Function return types (`sym -> is_float`) known in this file.
    fn_ret_float: BTreeMap<String, bool>,
    /// The functions of the first source that can start the program, in source order (ADR 0284).
    entries: Vec<EntryPoint>,
    /// The names of all inputs (ADR 0052).
    env: Rc<NameEnv>,
    pub(crate) input_index: usize,
    /// The module being lowered: the package, or the package plus an `object` name.
    pub(crate) module_path: ModulePath,
    /// The enclosing packages and objects, outermost first (ADR 0056).
    pub(crate) scopes: Vec<Scope>,
    /// The names this file defines in each of its modules (ADR 0052: the names of a package
    /// that this file defines come before imports; those of other files come after).
    file_names: BTreeMap<ModulePath, BTreeSet<String>>,
    /// The imports in scope, in source order.
    pub(crate) imports: Vec<ImportItem>,
    /// The name generators of the modules lowered so far, by module path.
    fresh_by_module: BTreeMap<ModulePath, Fresh>,
    arm: Rc<ArmState>,
    /// The number of parameters in each parameter list of the `def`s of this file, by
    /// symbol (ADR 0063).
    param_lists: Rc<BTreeMap<String, Vec<usize>>>,
    /// The parameter lists of the local `def`s, by lifted symbol (ADR 0063).
    local_param_lists: BTreeMap<String, Vec<usize>>,
    /// Class/trait/object/enum metadata collected across all inputs (ADR 0070).
    pub(crate) class_metas: Rc<BTreeMap<String, ScalaClassMeta>>,
    /// Top-level & object `val`/`var`/`lazy val` metadata across all inputs (ADR 0070).
    val_metas: Rc<BTreeMap<String, ValMetaEntry>>,
    /// Static class symbol for local IR variables (`_x -> "C"`) when known.
    var_classes: BTreeMap<String, String>,
    /// The variables that hold the closure of an argument given by name (ADR 0298).
    by_name_vars: BTreeSet<String>,
    /// Static return class symbol for functions/methods.
    fn_ret_class: BTreeMap<String, String>,
    /// Currently lowered class/trait/anonymous class symbol and its `this` IR var.
    pub(crate) current_class: Option<String>,
    current_this: Option<String>,
    /// All method/field names defined on any class/trait in `NameEnv`.
    all_class_members: Rc<BTreeSet<String>>,
    /// Enum methods indexed by method name -> `(enum_sym, case_ctor_sym, tag, arity)`.
    enum_by_method: Rc<BTreeMap<String, EnumMethodEntry>>,
    /// Case class own/inherited methods indexed by method name -> `(fn_sym, ctor_sym, tag, ctor_arity, method_arity)`.
    case_class_by_method: Rc<BTreeMap<String, CaseClassMethodEntry>>,
    /// Implicit candidates (`given` / `implicit`) across all inputs (ADR 0071).
    given_cands: Rc<Vec<ImplicitCandidate>>,
    /// Extension method candidates (`extension` / `implicit class`) across all inputs (ADR 0071).
    ext_cands: Rc<Vec<ExtensionCandidate>>,
    /// Function/method type signatures across all inputs (ADR 0071).
    def_sigs: Rc<BTreeMap<String, DefSigMeta>>,
    /// Active `using`/`implicit` bindings in the current function/block scope.
    local_implicits: Vec<(String, Ty)>,
    /// Type parameter names currently in scope (`def f[A]`, `given [A]`, `extension [A]`).
    pub(crate) current_type_params: BTreeSet<String>,
    /// Static `Ty` of local IR variables when known.
    var_tys: BTreeMap<String, Ty>,
    type_functions: TypeFunctions,
    /// Active placeholder `_` spans `(start, end)` -> `(var_name, class_sym, ty)`.
    placeholders: BTreeMap<(usize, usize), PlaceholderBinding>,
    /// Named imports skipped as stdlib/JDK paths (e.g. `MessageDigest` -> `java.security.MessageDigest`).
    stdlib_named_imports: BTreeMap<String, Vec<String>>,
    /// Wildcard imports skipped as stdlib/JDK paths (e.g. `java.util`).
    stdlib_wildcard_imports: Vec<Vec<String>>,
    /// Symbols explicitly defined by user inputs (before merging embedded stdlib).
    user_symbols: BTreeSet<String>,
    /// Per-module counters synchronized with `collect_stats`/`collect_object`.
    given_counter: usize,
    ext_counter: usize,
    /// The values for the types of the type parameters that the current function has.
    types: BTreeMap<String, FrontendExpr>,
    /// The type arguments of the call that is being lowered.
    call_types: BTreeMap<String, Ty>,
    /// What the inference found for the overloaded function of the call.
    call_overload: Option<Overload>,
    /// The type parameters whose types each local function gets.
    local_types: BTreeMap<String, Vec<String>>,
    /// The names of the methods of the anonymous classes for the inference.
    type_keys: BTreeMap<String, String>,
    /// The path of the source, in the messages of a program that stops.
    file: Rc<str>,
    /// Whether the source is one of the embedded library, where a form without a lowering stops the
    /// program instead of the compilation (ADR 0307).
    embedded: bool,
    /// The `def` that a `return` leaves.
    returns: Option<Returns>,
}

impl LowerCtx {
    fn new(input_index: usize, env: Rc<NameEnv>) -> Self {
        let user_symbols: BTreeSet<String> = if input_index < 10_000 {
            env.modules
                .values()
                .flat_map(|m| m.names.iter())
                .filter(|n| !n.name.starts_with('%'))
                .map(|n| n.symbol.clone())
                .collect()
        } else {
            BTreeSet::new()
        };
        let env = if input_index < 10_000 {
            Rc::new(crate::stdlib::merge_env(&env))
        } else {
            env
        };
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("_Cons", TAG_CONS, 2);
        ctors.register_fixed("None", TAG_NONE, 0);
        ctors.register_fixed("Some", TAG_SOME, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);
        ctors.register_fixed("_Inst", TAG_INST, 2);

        let class_metas = env_class_metas(&env);
        let val_metas = env_val_metas(&env);
        let mut all_class_members = BTreeSet::new();
        let mut enum_by_method: BTreeMap<String, Vec<(String, String, u32, usize)>> =
            BTreeMap::new();
        let mut case_class_by_method: BTreeMap<String, CaseClassMethodEntry> = BTreeMap::new();
        for m in class_metas.values() {
            for f in &m.ctor_params {
                all_class_members.insert(f.name.clone());
            }
            for f in &m.body_fields {
                all_class_members.insert(f.name.clone());
            }
            for meth in &m.methods {
                all_class_members.insert(meth.name.clone());
                if m.kind == ClassKind::Enum && !meth.is_abstract {
                    let entry = enum_by_method.entry(meth.name.clone()).or_default();
                    for (csym, tag, arity) in &m.enum_cases {
                        entry.push((m.symbol.clone(), csym.clone(), *tag, *arity));
                    }
                }
            }
            if m.kind == ClassKind::CaseClass {
                let tag = ctor_hash(&m.symbol);
                let ctor_arity = cases::layout(m).map_or(m.ctor_params.len(), |l| l.fields.len());
                let mut seen_methods = BTreeSet::new();
                for meth in &m.methods {
                    if !meth.is_abstract {
                        seen_methods.insert(meth.name.clone());
                        case_class_by_method
                            .entry(meth.name.clone())
                            .or_default()
                            .push((
                                format!("{}__{}", m.symbol, meth.name),
                                m.symbol.clone(),
                                tag,
                                ctor_arity,
                                meth.arity,
                            ));
                    }
                }
                let lin = linearized_ancestors(&m.symbol, &class_metas);
                for anc_sym in lin.iter().rev() {
                    if anc_sym == &m.symbol {
                        continue;
                    }
                    let Some(anc_meta) = class_metas.get(anc_sym) else {
                        continue;
                    };
                    for meth in &anc_meta.methods {
                        if !(anc_sym == "scala__Throwable" && meth.name == exceptions::GET_MESSAGE)
                            && !meth.is_abstract
                            && seen_methods.insert(meth.name.clone())
                        {
                            case_class_by_method
                                .entry(meth.name.clone())
                                .or_default()
                                .push((
                                    format!("{}__inh_{}", m.symbol, meth.name),
                                    m.symbol.clone(),
                                    tag,
                                    ctor_arity,
                                    meth.arity,
                                ));
                        }
                    }
                }
            }
        }
        all_class_members.extend(env_anon_members(&env));
        for m in class_metas.values() {
            if m.kind == ClassKind::Enum {
                for (csym, tag, arity) in &m.enum_cases {
                    ctors.register_fixed(csym, *tag, *arity);
                }
            }
        }

        let given_cands = env_given_candidates(&env);
        let ext_cands = env_ext_candidates(&env);
        let def_sigs = env_def_sigs(&env);

        Self {
            ctors,
            funcs: Vec::new(),
            fresh: Fresh::with_prefix(generated_symbol(&ModulePath::default(), input_index, "")),
            field_accessors: BTreeMap::new(),
            fn_ret_float: BTreeMap::new(),
            entries: Vec::new(),
            env,
            input_index,
            module_path: ModulePath::default(),
            scopes: Vec::new(),
            file_names: BTreeMap::new(),
            imports: Vec::new(),
            fresh_by_module: BTreeMap::new(),
            arm: Rc::new(ArmState::default()),
            param_lists: Rc::new(BTreeMap::new()),
            local_param_lists: BTreeMap::new(),
            class_metas: Rc::new(class_metas),
            val_metas: Rc::new(val_metas),
            var_classes: BTreeMap::new(),
            by_name_vars: BTreeSet::new(),
            fn_ret_class: BTreeMap::new(),
            current_class: None,
            current_this: None,
            all_class_members: Rc::new(all_class_members),
            enum_by_method: Rc::new(enum_by_method),
            case_class_by_method: Rc::new(case_class_by_method),
            given_cands: Rc::new(given_cands),
            ext_cands: Rc::new(ext_cands),
            def_sigs: Rc::new(def_sigs),
            local_implicits: Vec::new(),
            current_type_params: BTreeSet::new(),
            var_tys: BTreeMap::new(),
            type_functions: TypeFunctions::default(),
            placeholders: BTreeMap::new(),
            stdlib_named_imports: BTreeMap::new(),
            stdlib_wildcard_imports: Vec::new(),
            user_symbols,
            given_counter: 0,
            ext_counter: 0,
            file: "".into(),
            embedded: false,
            returns: None,
            types: BTreeMap::new(),
            call_types: BTreeMap::new(),
            call_overload: None,
            local_types: BTreeMap::new(),
            type_keys: BTreeMap::new(),
        }
    }

    /// A context that resolves the names of the file `root`.
    pub(crate) fn for_names(input_index: usize, env: Rc<NameEnv>, root: &CstNode) -> Self {
        let mut ctx = Self::new(input_index, env);
        ctx.name_file(root);
        ctx
    }

    fn name_file(&mut self, root: &CstNode) {
        for (path, names) in interface_modules(root) {
            self.file_names
                .entry(path)
                .or_default()
                .extend(names.into_iter().map(|n| n.name));
        }
    }

    /// A copy for lowering a match arm: same tables, no functions of its own yet.
    fn snapshot(&self) -> Self {
        Self {
            ctors: self.ctors.clone(),
            funcs: Vec::new(),
            fresh: self.fresh.clone(),
            field_accessors: self.field_accessors.clone(),
            fn_ret_float: self.fn_ret_float.clone(),
            entries: Vec::new(),
            env: self.env.clone(),
            input_index: self.input_index,
            module_path: self.module_path.clone(),
            scopes: self.scopes.clone(),
            file_names: self.file_names.clone(),
            imports: self.imports.clone(),
            fresh_by_module: BTreeMap::new(),
            arm: self.arm.clone(),
            types: self.types.clone(),
            call_types: self.call_types.clone(),
            call_overload: None,
            local_types: self.local_types.clone(),
            type_keys: self.type_keys.clone(),
            param_lists: self.param_lists.clone(),
            local_param_lists: self.local_param_lists.clone(),
            class_metas: self.class_metas.clone(),
            val_metas: self.val_metas.clone(),
            var_classes: self.var_classes.clone(),
            by_name_vars: self.by_name_vars.clone(),
            fn_ret_class: self.fn_ret_class.clone(),
            current_class: self.current_class.clone(),
            current_this: self.current_this.clone(),
            all_class_members: self.all_class_members.clone(),
            enum_by_method: self.enum_by_method.clone(),
            case_class_by_method: self.case_class_by_method.clone(),
            given_cands: self.given_cands.clone(),
            ext_cands: self.ext_cands.clone(),
            def_sigs: self.def_sigs.clone(),
            local_implicits: self.local_implicits.clone(),
            current_type_params: self.current_type_params.clone(),
            var_tys: self.var_tys.clone(),
            type_functions: self.type_functions.clone(),
            placeholders: self.placeholders.clone(),
            stdlib_named_imports: self.stdlib_named_imports.clone(),
            stdlib_wildcard_imports: self.stdlib_wildcard_imports.clone(),
            user_symbols: self.user_symbols.clone(),
            given_counter: self.given_counter,
            ext_counter: self.ext_counter,
            file: self.file.clone(),
            embedded: self.embedded,
            returns: self.returns.clone(),
        }
    }

    /// A form without a lowering: the error `err`, and in the embedded library, whose unused
    /// parts must not stop a compilation, code that writes it and stops (ADR 0307).
    fn reject(&mut self, err: String) -> Result<TypedExpr, String> {
        if self.embedded {
            Ok(TypedExpr::scalar(self.stop(&err)))
        } else {
            Err(err)
        }
    }

    /// Code that writes `err` with the path of the source and stops the program (ADR 0305, 6).
    fn stop(&mut self, err: &str) -> FrontendExpr {
        let text = format!("{}:{err}", self.file);
        unsupported(&mut self.fresh, &text)
    }

    fn reject_expr(&mut self, node: &CstNode) -> Result<TypedExpr, String> {
        self.reject(unsupported_expression(node))
    }

    /// Like [`Self::reject`]: the embedded library stops where it tries the pattern.
    fn reject_pattern(&self, node: &CstNode) -> Result<Pat, String> {
        let err = unsupported_pattern(node);
        if self.embedded {
            Ok(Pat::Unsupported(format!("{}:{err}", self.file)))
        } else {
            Err(err)
        }
    }

    /// Code that stops the program at a member that the instances of `class` do not have.
    fn stop_without_member(&mut self, class: &str) -> FrontendExpr {
        let text = format!(
            "{}: unsupported member of `{}`",
            self.file,
            symbol_name(class)
        );
        unsupported(&mut self.fresh, &text)
    }

    /// Code that stops the program where it uses a member that the type of the receiver does not
    /// have, or whose type is not known (ADR 0305, 6).
    fn unknown_member(
        &mut self,
        recv: &TypedExpr,
        name: &str,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        let at = &node.span.start;
        let err = match type_name(recv) {
            Some(ty) => format!(
                "{}:{}: unsupported member `{ty}.{name}`",
                at.line, at.column
            ),
            None => format!(
                "{}:{}: cannot determine the type for `{name}`",
                at.line, at.column
            ),
        };
        Ok(TypedExpr::scalar(self.stop(&err)))
    }

    fn normalize_seq_ty(&self, ty: Ty) -> Ty {
        if ty.head_con() == Some("Seq")
            && self
                .resolve_class_by_parts(&["Seq".to_owned()])
                .is_none_or(|c| is_library_class(&c))
        {
            return replace_head_con(ty, "List");
        }
        ty
    }

    /// The written type of a variable, a field or a result if its members are those of the
    /// library: `String`, `Array`, `List`, `Seq` and `Option`. The other types are not kept.
    fn library_ty(&self, ty: Ty) -> Option<Ty> {
        let ty = self.normalize_seq_ty(ty);
        let head = ty.head_con()?;
        let known = matches!(head, "String" | "Array")
            || matches!(head, "List" | "Option")
                && self
                    .resolve_class_by_parts(&[head.to_owned()])
                    .is_none_or(|c| is_library_class(&c));
        known.then_some(ty)
    }

    /// Keep the written types of the parameters `vars` of a `def` (see [`Self::library_ty`]).
    fn note_param_types(&mut self, dd: &CstNode, vars: &[String]) {
        self.note_by_name_params(dd, vars);
        let Some(clauses) = dd.child_rule("DefParamClauses") else {
            return;
        };
        for (param, var) in explicit_params(clauses).into_iter().zip(vars) {
            if let Some(ty) = param
                .child_rule("ParamType")
                .map(|t| parse_scala_type(t, &self.current_type_params))
                .and_then(|ty| self.library_ty(ty))
            {
                self.var_tys.insert(var.clone(), ty);
            }
        }
    }

    /// Finish a match-arm lowering: hand back the name generator, report the functions and
    /// constructors it made, and record its error (ADR 0052 `I3`).
    fn finish_arm(
        self,
        fr: &mut Fresh,
        res: Result<FrontendExpr, String>,
        fallback: FrontendExpr,
    ) -> FrontendExpr {
        *fr = self.fresh;
        self.arm.funcs.borrow_mut().extend(self.funcs);
        self.arm.ctors.borrow_mut().extend(self.ctors.ctors);
        res.unwrap_or_else(|e| {
            self.arm.err.borrow_mut().get_or_insert(e);
            fallback
        })
    }

    /// Take what match-arm lowerings reported; fail with the first error.
    fn drain_arms(&mut self) -> Result<(), String> {
        self.funcs.append(&mut self.arm.funcs.borrow_mut());
        for (name, (tag, arity)) in self.arm.ctors.borrow_mut().drain(..) {
            if !self.ctors.ctors.contains_key(&name) {
                self.ctors.register_fixed(name, tag, arity);
            }
        }
        match self.arm.err.borrow_mut().take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Enter the module `path` (a package or an `object`): switch to its name generator and
    /// open its scope. Returns the previous module.
    pub(crate) fn enter_module(
        &mut self,
        path: ModulePath,
        package: bool,
    ) -> (ModulePath, Fresh, usize, usize) {
        self.scopes.push(Scope {
            path: path.clone(),
            package,
        });
        let fresh = self
            .fresh_by_module
            .remove(&path)
            .unwrap_or_else(|| Fresh::with_prefix(generated_symbol(&path, self.input_index, "")));
        let prev_fresh = std::mem::replace(&mut self.fresh, fresh);
        let prev_module = std::mem::replace(&mut self.module_path, path);
        let prev_g = std::mem::replace(&mut self.given_counter, 0);
        let prev_e = std::mem::replace(&mut self.ext_counter, 0);
        (prev_module, prev_fresh, prev_g, prev_e)
    }

    pub(crate) fn leave_module(
        &mut self,
        (prev_module, prev_fresh, prev_g, prev_e): (ModulePath, Fresh, usize, usize),
    ) {
        self.scopes.pop();
        let fresh = std::mem::replace(&mut self.fresh, prev_fresh);
        let path = std::mem::replace(&mut self.module_path, prev_module);
        self.fresh_by_module.insert(path, fresh);
        self.given_counter = prev_g;
        self.ext_counter = prev_e;
    }

    fn lower_compilation_unit(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        let stats = top_stats(root);
        let package = package_path(&stats);
        let mut lists = env_param_lists(&self.env);
        collect_param_lists(&package, &stats, &mut lists);
        self.param_lists = Rc::new(lists);
        self.name_file(root);
        let outer = self.enter_module(package, true);
        self.lower_top_stats(&stats, is_entry)?;
        self.leave_module(outer);
        if is_entry && !self.funcs.iter().any(|f| f.name == "mimoid_entry") {
            match self.entries.as_slice() {
                [] => {}
                [entry] => {
                    let target = entry.symbol.clone();
                    let entry = self.entry(&target);
                    self.funcs.push(entry);
                }
                entries => {
                    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
                    return Err(format!("several main functions: {}", names.join(", ")));
                }
            }
        }
        Ok(())
    }

    /// Lower the top statements of the current package.
    fn lower_top_stats(&mut self, stats: &[&CstNode], is_entry: bool) -> Result<(), String> {
        // Pass 1: register enums & case classes first so ctors are known before functions.
        for stat in stats {
            if let Some(def) = stat.child_rule("Def")
                && let Some(tmpl) = def.child_rule("TmplDef")
            {
                if let Some(ed) = tmpl.child_rule("EnumDef") {
                    self.register_enum(ed);
                } else if let Some(cd) = tmpl.child_rule("ClassDef") {
                    self.register_case_class(cd);
                }
            }
        }
        // Pass 2: lower objects and top-level definitions (ADR 0051: every other
        // declaration is either no-code or reported as unsupported, in source order).
        for stat in stats {
            self.lower_top_stat(stat, is_entry)?;
        }
        Ok(())
    }

    /// Lower a `package a { ... }` block (ADR 0056): its statements belong to the module
    /// `path`, and its imports end with it.
    fn lower_packaging(
        &mut self,
        path: ModulePath,
        stats: &[&CstNode],
        is_entry: bool,
    ) -> Result<(), String> {
        let outer = self.enter_module(path, true);
        let outer_imports = self.imports.len();
        self.lower_top_stats(stats, is_entry)?;
        self.imports.truncate(outer_imports);
        self.leave_module(outer);
        Ok(())
    }

    /// Classify one `TopStat` (ADR 0051, ADR 0070).
    /// Lowered: `def`, `val`/`var`, `class`/`trait`, `enum`, `object` (also `package object`),
    /// `package a { ... }` (ADR 0056).
    /// No-code: `import`/`export`, `end` markers, `type`, a `package` clause without a body,
    /// empty `case class`/`trait`/`enum` without body definitions (registered in pass 1).
    /// Everything else (`given`, `extension`) is an unsupported declaration until ADR 0071.
    fn lower_top_stat(&mut self, stat: &CstNode, is_entry: bool) -> Result<(), String> {
        if let Some(imp) = stat.child_rule("Import") {
            return self.push_import(imp);
        }
        if stat.child_rule("EndMarker").is_some() {
            return Ok(());
        }
        if let Some(pkg) = stat.child_rule("Packaging") {
            if let Some(obj) = pkg.child_rule("ObjectDef") {
                return self.lower_object(obj, is_entry);
            }
            if let Some((path, stats)) = packaging_block(&self.module_path, pkg) {
                return self.lower_packaging(path, &stats, is_entry);
            }
            if pkg.child_rule("PackageBody").is_none() {
                return Ok(());
            }
            return Err(unsupported_declaration(pkg));
        }
        if let Some(ext) = stat.child_rule("Extension") {
            return self.lower_extension(ext);
        }
        let Some(def) = stat.child_rule("Def") else {
            return Err(unsupported_declaration(decl_node(stat)));
        };
        if let Some(dd) = def.child_rule("DefDef") {
            let f = self.lower_top_def(dd, &BTreeMap::new(), &BTreeSet::new())?;
            let (symbol, params) = (f.name.clone(), f.params.len());
            self.funcs.push(f);
            if is_entry {
                self.add_entry_point(stat, dd, &symbol, params, false)?;
            }
            return Ok(());
        }
        if let Some(pd) = def.child_rule("PatDef") {
            return self.lower_module_patdef(stat, def, pd);
        }
        if def.child_rule("TypeDef").is_some() {
            return Ok(());
        }
        if let Some(tmpl) = def.child_rule("TmplDef") {
            if let Some(obj) = tmpl.child_rule("ObjectDef") {
                return self.lower_object(obj, is_entry);
            }
            if let Some(gd) = tmpl.child_rule("GivenDef") {
                return self.lower_given_def(gd);
            }
            if let Some(cd) = tmpl.child_rule("ClassDef") {
                return self.lower_class_decl(cd, tmpl);
            }
            if let Some(ed) = tmpl.child_rule("EnumDef") {
                return self.lower_enum_decl(ed);
            }
            return Err(unsupported_declaration(decl_node(tmpl)));
        }
        Err(unsupported_declaration(decl_node(def)))
    }

    fn register_enum(&mut self, ed: &CstNode) {
        let Some((_, cases)) = enum_cases(&self.module_path, ed) else {
            return;
        };
        for (symbol, _, fields) in cases {
            self.ctors.get_or_register(&symbol, fields.len());
        }
    }

    fn register_case_class(&mut self, cd: &CstNode) {
        let Some((symbol, _, fields)) = class_ctor(&self.module_path, cd) else {
            return;
        };
        let layout = self.class_metas.get(&symbol).and_then(cases::layout);
        let fields: Vec<(String, bool)> = match layout {
            Some(l) => (l.fields.into_iter())
                .map(|(f, cell)| (f.name, cell))
                .collect(),
            None => fields.into_iter().map(|f| (f, false)).collect(),
        };
        let arity = fields.len();
        let tag = self.ctors.get_or_register(&symbol, arity);
        for (idx, (fname, cell)) in fields.into_iter().enumerate() {
            self.field_accessors.entry(fname).or_default().push((
                symbol.clone(),
                tag,
                arity,
                idx,
                cell,
            ));
        }
    }

    /// Bring the names of an `import` into scope (ADR 0052). An `import` of a module that is
    /// neither among the inputs nor in the standard library is an error; `export` is not
    /// handled.
    pub(crate) fn push_import(&mut self, imp: &CstNode) -> Result<(), String> {
        if imp.has_token("export") {
            return Ok(());
        }
        for ie in imp.child_rules("ImportExpr") {
            let mut path: Vec<String> = ie
                .child_rule("SimpleRef")
                .and_then(|sr| sr.child_rule("Id"))
                .map(node_id_text)
                .into_iter()
                .collect();
            let sels = ie.child_rules("ImportSel");
            // `import a.b as c` / `import a as c`; `as _` imports nothing.
            let rename = ie.child_rule("Id").map(node_id_text);
            if ie.has_token("_") {
                continue;
            }
            let Some((last, init)) = sels.split_last() else {
                // `import Util as U`
                let Some(name) = path.pop() else {
                    continue;
                };
                let local = rename.unwrap_or_else(|| name.clone());
                self.push_named(imp, &[], local, name)?;
                continue;
            };
            path.extend(
                init.iter()
                    .filter_map(|s| s.child_rule("Id"))
                    .map(node_id_text),
            );
            if let Some(id) = last.child_rule("Id") {
                let name = node_id_text(id);
                let local = rename.unwrap_or_else(|| name.clone());
                self.push_named(imp, &path, local, name)?;
            } else if let Some(sels) = last.child_rule("ImportSelectors") {
                let mut hidden = BTreeSet::new();
                for ns in sels.child_rules("NamedSelector") {
                    let ids: Vec<String> =
                        ns.child_rules("Id").into_iter().map(node_id_text).collect();
                    let Some(name) = ids.first().cloned() else {
                        continue;
                    };
                    hidden.insert(name.clone());
                    if ns.has_token("_") {
                        continue;
                    }
                    let local = ids.get(1).cloned().unwrap_or_else(|| name.clone());
                    self.push_named(imp, &path, local, name)?;
                }
                let wildcard = sels
                    .child_rules("WildCardSelector")
                    .iter()
                    .any(|w| !w.has_token("given"));
                if wildcard {
                    self.push_wildcard(imp, &path, hidden)?;
                }
            } else if last.has_token("*") || last.has_token("_") {
                self.push_wildcard(imp, &path, BTreeSet::new())?;
            }
        }
        Ok(())
    }

    fn push_named(
        &mut self,
        imp: &CstNode,
        prefix: &[String],
        local: String,
        name: String,
    ) -> Result<(), String> {
        let mut full = prefix.to_vec();
        full.push(name.clone());
        let target = self.resolve_module_ref(&full);
        let member_of = if prefix.is_empty() {
            None
        } else {
            self.resolve_module_ref(prefix)
        };
        if target.is_none() && member_of.is_none() {
            if is_stdlib_path(&full) {
                let norm = strip_root_prefix(&full).to_vec();
                self.stdlib_named_imports.insert(local, norm);
                return Ok(());
            }
            let missing = if prefix.is_empty() { &full[..] } else { prefix };
            return Err(unknown_module(imp, &missing.join(".")));
        }
        self.imports.push(ImportItem::Named {
            local,
            name,
            member_of,
            target,
        });
        Ok(())
    }

    fn push_wildcard(
        &mut self,
        imp: &CstNode,
        path: &[String],
        hidden: BTreeSet<String>,
    ) -> Result<(), String> {
        match self.resolve_module_ref(path) {
            Some(module) => {
                self.imports.push(ImportItem::Wildcard { module, hidden });
                Ok(())
            }
            None if is_stdlib_path(path) => {
                self.stdlib_wildcard_imports
                    .push(strip_root_prefix(path).to_vec());
                Ok(())
            }
            None => Err(unknown_module(imp, &path.join("."))),
        }
    }

    /// A name of `path` whose kind satisfies `want`; with `public_only`, only a public one.
    pub(crate) fn find_in(
        &self,
        path: &ModulePath,
        name: &str,
        public_only: bool,
        want: fn(&NameKind) -> bool,
    ) -> Option<ExportedName> {
        let entry = self.env.modules.get(path)?;
        entry
            .names
            .iter()
            .find(|n| {
                let visible = n.public
                    || !public_only
                    || entry.names.iter().any(|m| {
                        m.name
                            .strip_prefix(VIS_META_PREFIX)
                            .is_some_and(|sym| sym == n.symbol)
                            && self.module_path.0.iter().any(|seg| seg == &m.symbol)
                    });
                n.name == name && visible && !matches!(n.kind, NameKind::Module) && want(&n.kind)
            })
            .cloned()
    }

    /// Resolve an unqualified name that is not a local (ADR 0052, ADR 0056 `I2`): the
    /// enclosing scopes from the innermost outward (an `object` with its private names, a
    /// package with the definitions this file gives it), then the imports (a named import
    /// beats a wildcard one; two of the same strength that give different definitions are an
    /// error), then the other files of the enclosing packages, innermost first. Builtins are
    /// the caller's.
    pub(crate) fn resolve_name(
        &self,
        name: &str,
        want: fn(&NameKind) -> bool,
        node: &CstNode,
    ) -> Result<Option<ExportedName>, String> {
        for s in self.scopes.iter().rev() {
            let own = !s.package
                || self
                    .file_names
                    .get(&s.path)
                    .is_some_and(|names| names.contains(name));
            if own && let Some(n) = self.find_in(&s.path, name, false, want) {
                return Ok(Some(n));
            }
        }
        let named = self
            .imports
            .iter()
            .filter_map(|i| match i {
                ImportItem::Named {
                    local,
                    name: orig,
                    member_of: Some(m),
                    ..
                } if local == name => self.find_in(m, orig, true, want),
                _ => None,
            })
            .collect();
        if let Some(n) = unique_name(named, name, node)? {
            return Ok(Some(n));
        }
        let wild = self
            .imports
            .iter()
            .filter_map(|i| match i {
                ImportItem::Wildcard { module, hidden } if !hidden.contains(name) => {
                    self.find_in(module, name, true, want)
                }
                _ => None,
            })
            .collect();
        if let Some(n) = unique_name(wild, name, node)? {
            return Ok(Some(n));
        }
        if let Some(n) = self
            .scopes
            .iter()
            .rev()
            .filter(|s| s.package)
            .find_map(|s| self.find_in(&s.path, name, false, want))
        {
            return Ok(Some(n));
        }
        for implicit_mod in [
            ModulePath::from_dotted("scala.Predef"),
            ModulePath::from_dotted("scala"),
        ] {
            if let Some(n) = self.find_in(&implicit_mod, name, true, want) {
                return Ok(Some(n));
            }
        }
        Ok(None)
    }

    /// Resolve the module that `parts` names: a module nested in the enclosing scopes, from
    /// the innermost outward (ADR 0056 `I3`), then (ADR 0052) a full module path, an imported
    /// module or its alias, and a module relative to a wildcard import. A module inside a
    /// `private` or `protected` object is found only from inside that object's parent.
    pub(crate) fn resolve_module_ref(&self, parts: &[String]) -> Option<ModulePath> {
        let has =
            |p: ModulePath| (self.env.has_module(&p) && self.module_accessible(&p)).then_some(p);
        match parts.split_first() {
            None => return None,
            Some((root, rest)) if root == "_root_" => {
                return if rest.is_empty() {
                    None
                } else {
                    has(ModulePath(rest.to_vec()))
                };
            }
            Some(_) => {}
        }
        if let Some(p) = self
            .scopes
            .iter()
            .rev()
            .find_map(|s| has(ModulePath([&s.path.0[..], parts].concat())))
        {
            return Some(p);
        }
        if let Some(p) = has(ModulePath(parts.to_vec())) {
            return Some(p);
        }
        for item in &self.imports {
            if let ImportItem::Named {
                local,
                target: Some(t),
                ..
            } = item
                && *local == parts[0]
                && let Some(p) = has(ModulePath([&t.0[..], &parts[1..]].concat()))
            {
                return Some(p);
            }
        }
        for item in &self.imports {
            if let ImportItem::Wildcard { module, hidden } = item
                && !hidden.contains(&parts[0])
                && let Some(p) = has(ModulePath([&module.0[..], parts].concat()))
            {
                return Some(p);
            }
        }
        for implicit_mod in [
            ModulePath::from_dotted("scala.Predef"),
            ModulePath::from_dotted("scala"),
        ] {
            if let Some(p) = has(ModulePath([&implicit_mod.0[..], parts].concat())) {
                return Some(p);
            }
        }
        None
    }

    /// Whether the current module may name `path`: every `private` or `protected` object on
    /// the way to it is seen from inside its parent (ADR 0052 `I7`, ADR 0056).
    fn module_accessible(&self, path: &ModulePath) -> bool {
        (1..=path.0.len()).all(|k| {
            let parent = &path.0[..k - 1];
            let hidden = self
                .env
                .modules
                .get(&ModulePath(parent.to_vec()))
                .is_some_and(|e| {
                    e.names
                        .iter()
                        .any(|n| n.name == path.0[k - 1] && n.kind == NameKind::Module && !n.public)
                });
            !hidden || self.module_path.0.starts_with(parent)
        })
    }

    fn can_access_private(&self, module: &ModulePath) -> bool {
        if self.module_path.0.starts_with(&module.0) {
            return true;
        }
        if let Some(ref cur_cls) = self.current_class
            && let Some((last, parent)) = module.0.split_last()
        {
            let parent_mod = ModulePath(parent.to_vec());
            let cur_cls = cur_cls.strip_suffix(OBJ_META_SUFFIX).unwrap_or(cur_cls);
            if qualified_symbol(&parent_mod, last) == cur_cls {
                return true;
            }
        }
        false
    }

    /// Resolve a qualified name `M.f` (or `M.f.g...`, where the parts after `f` are member
    /// accesses on its value): the longest prefix that names a module, then the member in
    /// it. Private members are found only from the module itself, the modules inside
    /// it, and its companion class. Returns the definition and the number of parts it covers.
    pub(crate) fn resolve_qualified(
        &self,
        parts: &[String],
        want: fn(&NameKind) -> bool,
    ) -> Option<(ExportedName, usize)> {
        (1..parts.len()).rev().find_map(|k| {
            let m = self.resolve_module_ref(&parts[..k])?;
            let private_ok = self.can_access_private(&m);
            self.find_in(&m, &parts[k], !private_ok, want)
                .map(|n| (n, k + 1))
        })
    }

    /// Resolve a constructor named by `parts` and register it in this module.
    fn resolve_ctor(
        &mut self,
        parts: &[String],
        node: &CstNode,
    ) -> Result<Option<(String, u32, usize)>, String> {
        let found = if parts.len() == 1 {
            self.resolve_name(&parts[0], is_ctor_kind, node)?
        } else {
            self.resolve_qualified(parts, is_ctor_kind)
                .filter(|(_, used)| *used == parts.len())
                .map(|(n, _)| n)
        };
        Ok(found.and_then(|n| match n.kind {
            NameKind::Constructor { tag, arity } => {
                let fields = self.con_arity(&n.symbol, arity);
                self.ctors.get_or_register(&n.symbol, fields);
                Some((n.symbol, tag, arity))
            }
            _ => None,
        }))
    }

    fn apply_resolved_checked(
        &mut self,
        n: &ExportedName,
        mut args: Vec<TypedExpr>,
        has_explicit_using: bool,
        err_node: Option<&CstNode>,
    ) -> Result<TypedExpr, String> {
        if !self.user_symbols.contains(&n.symbol) {
            if n.symbol == "scala__math__abs"
                && let Some(te) = self.lower_builtin_call("scala.math.abs", args.clone())
            {
                return Ok(te);
            }
            if n.symbol == "scala__math__round"
                && let Some(te) = self.lower_builtin_call("scala.math.round", args.clone())
            {
                return Ok(te);
            }
            if n.symbol == "scala__math__min"
                && let Some(te) = self.lower_builtin_call("scala.math.min", args.clone())
            {
                return Ok(te);
            }
            if n.symbol == "scala__math__max"
                && let Some(te) = self.lower_builtin_call("scala.math.max", args.clone())
            {
                return Ok(te);
            }
        }
        let mut out_ty = Ty::Undetermined;
        let mut ret_cs = self.fn_ret_class.get(&n.symbol).cloned();
        if let Some(sig) = self.def_sigs.get(&n.symbol).cloned() {
            let mut s = Subst::new();
            let vmap = fresh_var_map(&sig.type_params, &mut s);
            for (exp_ty, arg) in sig.explicit_params.iter().zip(args.iter()) {
                let inst_exp = instantiate_ty(exp_ty, &vmap);
                let _ = unify(&mut s, &inst_exp, &arg.ty);
            }
            if !has_explicit_using && !sig.implicit_params.is_empty() {
                let dummy = CstNode {
                    is_token: false,
                    kind: String::new(),
                    label: None,
                    text: String::new(),
                    span: Default::default(),
                    children: Vec::new(),
                };
                let nd = err_node.unwrap_or(&dummy);
                for imp_ty in &sig.implicit_params {
                    let req = s.apply(&instantiate_ty(imp_ty, &vmap));
                    let dict = self.resolve_implicit_for(&req, nd)?;
                    args.push(self.emit_resolved_dict(&dict));
                }
            }
            out_ty = self.normalize_seq_ty(strip_metas(
                &s.apply(&instantiate_ty(&sig.return_ty, &vmap)),
            ));
            if ret_cs.is_none()
                && let Some(hc) = ty_head_con(&out_ty)
            {
                ret_cs = self.resolve_class_by_parts(&[hc.to_owned()]);
            }
        }
        let arg_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
        match n.kind {
            NameKind::Constructor { tag, arity } => {
                let fields = self.con_arity(&n.symbol, arg_exprs.len().max(arity));
                self.ctors.get_or_register(&n.symbol, fields);
                let owner_meta = self.class_metas.values().find(|m| {
                    m.symbol == n.symbol || m.enum_cases.iter().any(|(cs, _, _)| cs == &n.symbol)
                });
                let class_sym = owner_meta.map(|m| m.symbol.clone());
                let ty = if out_ty != Ty::Undetermined {
                    out_ty
                } else if let Some(m) = owner_meta {
                    Ty::Con(symbol_name(&m.symbol))
                } else {
                    Ty::Con(n.name.clone())
                };
                Ok(TypedExpr {
                    expr: self.construct(&n.symbol, tag, arg_exprs),
                    is_float: false,
                    is_array: false,
                    is_str: false,
                    is_fn: false,
                    class_sym,
                    ty,
                    full: Ty::Undetermined,
                })
            }
            _ => Ok(TypedExpr {
                expr: self.call_of(&n.symbol, arg_exprs),
                is_float: self.fn_ret_float.get(&n.symbol).copied().unwrap_or(false)
                    || self.val_metas.get(&n.symbol).is_some_and(|v| v.1),
                is_array: self.val_metas.get(&n.symbol).is_some_and(|v| v.2)
                    || out_ty.head_con() == Some("Array"),
                is_str: self.val_metas.get(&n.symbol).is_some_and(|v| v.3),
                is_fn: false,
                class_sym: ret_cs,
                ty: out_ty,
                full: Ty::Undetermined,
            }),
        }
    }

    /// The value of a resolved definition referenced without arguments: a nullary
    /// constructor, or a call of a definition without explicit parameters (synthesizing
    /// any `using`/`implicit` parameters).
    fn value_of_resolved_checked(
        &mut self,
        n: &ExportedName,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        match n.kind {
            NameKind::Constructor { arity: 0, .. }
            | NameKind::Function { arity: 0 }
            | NameKind::Value => self.apply_resolved_checked(n, Vec::new(), false, Some(node)),
            // A closure, and not a variable, so that the effects of the function are found.
            _ => Ok(TypedExpr::scalar(self.function_value(&n.symbol))),
        }
    }

    pub(crate) fn expand_stdlib_candidates(&self, parts: &[String]) -> Vec<Vec<String>> {
        let norm = strip_root_prefix(parts);
        let mut out = vec![norm.to_vec()];
        if let Some(first) = norm.first()
            && let Some(full_prefix) = self.stdlib_named_imports.get(first)
        {
            let mut v = full_prefix.clone();
            v.extend(norm[1..].iter().cloned());
            out.push(v);
        }
        for wc in &self.stdlib_wildcard_imports {
            let mut v = wc.clone();
            v.extend(norm.iter().cloned());
            out.push(v);
        }
        out
    }

    fn classify_stdlib_or_macro_err(&self, parts: &[String], node: &CstNode) -> Option<String> {
        let norm = strip_root_prefix(parts);
        let expanded: Vec<String> = if let Some(first) = norm.first()
            && let Some(full_prefix) = self.stdlib_named_imports.get(first)
        {
            let mut v = full_prefix.clone();
            v.extend(norm[1..].iter().cloned());
            v
        } else if norm.len() == 1
            && let Some(wc) = self.stdlib_wildcard_imports.iter().find(|w| {
                matches!(
                    w.first().map(String::as_str),
                    Some("java" | "javax" | "jdk" | "sun")
                ) || is_macro_path(w)
                    || (w.first().map(String::as_str) == Some("scala")
                        && matches!(
                            w.get(1).map(String::as_str),
                            Some("concurrent" | "io" | "sys" | "reflect")
                        ))
            })
        {
            let mut v = wc.clone();
            v.extend(norm.iter().cloned());
            v
        } else {
            norm.to_vec()
        };
        if is_macro_path(&expanded) {
            return Some(unsupported_macro(node, &expanded.join(".")));
        }
        if is_stdlib_path(&expanded) {
            return Some(unsupported_jdk_symbol(node, &expanded.join(".")));
        }
        None
    }

    /// The value of a (possibly qualified) name referenced without arguments (ADR 0052).
    fn lower_name_value(
        &mut self,
        parts: &[String],
        ends: &[usize],
        env: &BTreeMap<String, Binding>,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        if let [raw] = parts {
            let end = name_end(node, ends, 1);
            if let Some(b) = env.get(raw) {
                return Ok(self.called(end, raw, |ctx| ctx.eval_binding(b)));
            }
            if let Some(n) = self.resolve_name(raw, any_kind, node)? {
                return self.called(end, raw, |ctx| ctx.value_of_resolved_checked(&n, node));
            }
            if let Some(m) = self.resolve_module_ref(parts) {
                let sym = qualified_symbol(&m, "");
                let sym = sym.strip_suffix("__").unwrap_or(&sym).to_owned();
                if self
                    .class_metas
                    .get(&obj_meta_key(&sym))
                    .is_some_and(|cm| cm.kind == ClassKind::Object && !cm.parent_refs.is_empty())
                {
                    return Ok(TypedExpr::inst(
                        app(format!("{sym}{OBJ_INST_SUFFIX}"), Vec::new()),
                        obj_meta_key(&sym),
                    ));
                }
            }
            if let Some(value) = self
                .expand_stdlib_candidates(parts)
                .into_iter()
                .find_map(|cand| stdlib_constant(&cand.join(".")))
            {
                return Ok(value);
            }
            if let Some(err) = self.classify_stdlib_or_macro_err(parts, node) {
                return Err(err);
            }
            return Err(unresolved_at(node, raw));
        }
        for cand in self.expand_stdlib_candidates(parts) {
            match cand.join(".").as_str() {
                "System.currentTimeMillis" | "java.lang.System.currentTimeMillis" => {
                    return Ok(TypedExpr::scalar(prim(
                        PrimOp::Div,
                        vec![
                            host_call(None, "rt_realtime_now", Vec::new()),
                            int(1_000_000),
                        ],
                    ))
                    .with_ty(Ty::Con("Long".to_owned())));
                }
                "System.nanoTime" | "java.lang.System.nanoTime" => {
                    return Ok(
                        TypedExpr::scalar(host_call(None, "rt_monotonic_now", Vec::new()))
                            .with_ty(Ty::Con("Long".to_owned())),
                    );
                }
                "Random.nextLong"
                | "scala.util.Random.nextLong"
                | "Random.nextInt"
                | "scala.util.Random.nextInt"
                | "Random.nextBoolean"
                | "scala.util.Random.nextBoolean"
                | "Random.nextFloat"
                | "scala.util.Random.nextFloat"
                | "Random.nextDouble"
                | "scala.util.Random.nextDouble" => {
                    let method = cand.last().map(String::as_str).unwrap_or_default();
                    let inst =
                        TypedExpr::inst(app(format!("{RANDOM}__default"), Vec::new()), RANDOM);
                    return self.lower_method_call(inst, method, Vec::new(), node);
                }
                _ => {}
            }
        }
        match parts.join(".").as_str() {
            "java.lang.Math.PI" => return Ok(TypedExpr::float(float_lit(std::f64::consts::PI))),
            "java.lang.Math.E" => return Ok(TypedExpr::float(float_lit(std::f64::consts::E))),
            "scala.compiletime.uninitialized" | "compiletime.uninitialized" => {
                return Ok(TypedExpr::scalar(int(0))); // default: Scala 3 compiletime.uninitialized yields JVM zero/null value
            }
            _ => {}
        }
        if self.resolve_module_ref(&parts[..1]).is_none() {
            // `Char.MaxValue.toInt`, `java.io.File.separatorChar.toInt`
            for used in (2..=parts.len()).rev() {
                let found = numbers::constant(&parts[..used].join(".")).or_else(|| {
                    self.expand_stdlib_candidates(&parts[..used])
                        .into_iter()
                        .find_map(|cand| stdlib_constant(&cand.join(".")))
                });
                let Some(mut value) = found else {
                    continue;
                };
                for (i, name) in parts.iter().enumerate().skip(used) {
                    value = self.typed_part(node, ends, i, value);
                    value = self.lower_property(value, name, node)?;
                }
                return Ok(value);
            }
        }
        if let Some((n, used)) = self.resolve_qualified(parts, any_kind) {
            let mut cur = self.called(name_end(node, ends, used), &parts[used - 1], |ctx| {
                ctx.value_of_resolved_checked(&n, node)
            })?;
            for (i, p) in parts.iter().enumerate().skip(used) {
                cur = self.typed_part(node, ends, i, cur);
                let end = name_end(node, ends, i + 1);
                cur = self.called(end, p, |ctx| ctx.lower_property(cur, p, node))?;
            }
            return Ok(cur);
        }
        // Inherited member on an `object O extends T`: `O.member`.
        for k in (1..parts.len()).rev() {
            if let Some(m) = self.resolve_module_ref(&parts[..k]) {
                let obj_sym = qualified_symbol(&m, "");
                let obj_sym = obj_sym.strip_suffix("__").unwrap_or(&obj_sym).to_owned();
                if self
                    .class_metas
                    .get(&obj_meta_key(&obj_sym))
                    .is_some_and(|cm| cm.kind == ClassKind::Object && !cm.parent_refs.is_empty())
                {
                    let mut cur = TypedExpr::inst(
                        app(format!("{obj_sym}{OBJ_INST_SUFFIX}"), Vec::new()),
                        obj_meta_key(&obj_sym),
                    );
                    for (i, p) in parts.iter().enumerate().skip(k) {
                        cur = self.typed_part(node, ends, i, cur);
                        let end = name_end(node, ends, i + 1);
                        cur = self.called(end, p, |ctx| ctx.lower_property(cur, p, node))?;
                    }
                    return Ok(cur);
                }
            }
        }
        if let Some(m) = self.resolve_module_ref(parts) {
            let sym = qualified_symbol(&m, "");
            let sym = sym.strip_suffix("__").unwrap_or(&sym).to_owned();
            if self
                .class_metas
                .get(&obj_meta_key(&sym))
                .is_some_and(|cm| cm.kind == ClassKind::Object && !cm.parent_refs.is_empty())
            {
                return Ok(TypedExpr::inst(
                    app(format!("{sym}{OBJ_INST_SUFFIX}"), Vec::new()),
                    obj_meta_key(&sym),
                ));
            }
        }
        if let Some(err) = self.classify_stdlib_or_macro_err(parts, node) {
            return Err(err);
        }
        Err(unresolved_at(node, &parts.join(".")))
    }

    /// Records the function `dd` of the statement `stat` when it can start the program (ADR 0284):
    /// a function with `@main`, a `main` with parameters, or a `main` without them in an object.
    fn add_entry_point(
        &mut self,
        stat: &CstNode,
        dd: &CstNode,
        symbol: &str,
        params: usize,
        in_object: bool,
    ) -> Result<(), String> {
        let name = dd.child_rule("Id").map(node_id_text).unwrap_or_default();
        let has_main_annotation = has_main_annotation(stat);
        if has_main_annotation && params > 0 {
            return Err(format!(
                "unsupported: the @main function `{name}` has parameters"
            ));
        }
        if !has_main_annotation && (name != "main" || (params == 0 && !in_object)) {
            return Ok(());
        }
        let symbol = if params == 0 {
            symbol.to_owned()
        } else {
            // main(args: Array[String]): a function without parameters for `mimoid_entry`.
            let wrap = generated_symbol(&self.module_path, self.input_index, "main_entry0");
            let args_vec = if params == 1 && main_uses_cli_args(dd) {
                vec![app("scala__runtime__CliArgs__cliArgs", Vec::new())]
            } else if params == 1 {
                vec![prim(
                    PrimOp::ArrayNew,
                    vec![int(0), str_lit("")], // default: unused or length-only main keeps empty Array[String] without CLI host effect
                )]
            } else {
                vec![int(0); params] // default: multi-parameter main has no CLI host effect
            };
            self.funcs.push(simple_fn(
                wrap.clone(),
                true,
                Vec::new(),
                app(symbol, args_vec),
            ));
            wrap
        };
        let name = self.module_path.child(&name).dotted();
        self.entries.push(EntryPoint { name, symbol });
        Ok(())
    }

    fn lower_object(&mut self, obj: &CstNode, is_entry: bool) -> Result<(), String> {
        let obj_name = obj
            .child_rule("Id")
            .map(node_id_text)
            .ok_or("object missing Id")?;
        let tstats = template_stats(obj);
        let obj_sym = qualified_symbol(&self.module_path, &obj_name);
        let has_parents = !parent_constr_apps(obj).is_empty();
        let obj_meta = has_parents
            .then(|| self.class_metas.get(&obj_meta_key(&obj_sym)).cloned())
            .flatten()
            .filter(|m| m.kind == ClassKind::Object);

        let outer = self.enter_module(self.module_path.child(&obj_name), false);
        let outer_imports = self.imports.len();

        // Register all defs inside the object first so mutual/forward calls work.
        for ts in &tstats {
            if let Some(def) = ts.child_rule("Def") {
                if let Some(tmpl) = def.child_rule("TmplDef") {
                    if let Some(ed) = tmpl.child_rule("EnumDef") {
                        self.register_enum(ed);
                    } else if let Some(cd) = tmpl.child_rule("ClassDef") {
                        self.register_case_class(cd);
                    }
                } else if let Some(dd) = def.child_rule("DefDef")
                    && let Some(id_n) = dd.child_rule("Id")
                {
                    let full_sym = self.module_def_symbol(&node_id_text(id_n), dd);
                    let ret_f = dd
                        .child_rule("Type")
                        .is_some_and(|t| is_float_type_text(&t.collect_text()));
                    self.fn_ret_float.insert(full_sym, ret_f);
                }
            }
        }

        // ADR 0051, ADR 0070, ADR 0071: lowered `def`, `val`/`var`, `class`/`trait`/`enum`, `given`, `extension`, `object`.
        for ts in &tstats {
            if let Some(imp) = ts.child_rule("Import") {
                self.push_import(imp)?;
                continue;
            }
            if ts.child_rule("EndMarker").is_some() {
                continue;
            }
            if let Some(ext) = ts.child_rule("Extension") {
                self.lower_extension(ext)?;
                continue;
            }
            let Some(def) = ts.child_rule("Def") else {
                return Err(unsupported_declaration(decl_node(ts)));
            };
            if def.child_rule("TypeDef").is_some() {
                continue;
            }
            if let Some(pd) = def.child_rule("PatDef") {
                self.lower_module_patdef(ts, def, pd)?;
                continue;
            }
            if let Some(tmpl) = def.child_rule("TmplDef") {
                if let Some(obj) = tmpl.child_rule("ObjectDef") {
                    self.lower_object(obj, is_entry)?;
                    continue;
                }
                if let Some(gd) = tmpl.child_rule("GivenDef") {
                    self.lower_given_def(gd)?;
                    continue;
                }
                if let Some(cd) = tmpl.child_rule("ClassDef") {
                    self.lower_class_decl(cd, tmpl)?;
                    continue;
                }
                if let Some(ed) = tmpl.child_rule("EnumDef") {
                    self.lower_enum_decl(ed)?;
                    continue;
                }
                return Err(unsupported_declaration(decl_node(tmpl)));
            }
            let Some(dd) = def.child_rule("DefDef") else {
                return Err(unsupported_declaration(decl_node(def)));
            };
            let is_main = dd
                .child_rule("Id")
                .is_some_and(|n| node_id_text(n) == "main");
            if has_parents && !is_main {
                // Emit both `O__m__impl(this_inst, params...)` for vtable dispatch and static `O__m(params...)`.
                let mname = dd.child_rule("Id").map(node_id_text).unwrap_or_default();
                let static_sym = self.module_def_symbol(&mname, dd);
                let (f_impl, types) = self.lower_object_method_impl(&obj_sym, &static_sym, dd)?;
                let impl_sym = f_impl.name.clone();
                let pnames: Vec<String> = (1..f_impl.params.len())
                    .map(|k| self.fresh.fresh(&format!("_oa{k}")))
                    .collect();
                self.funcs.push(f_impl);
                if is_entry {
                    self.add_entry_point(ts, dd, &static_sym, pnames.len(), true)?;
                }
                let instance = app(format!("{obj_sym}{OBJ_INST_SUFFIX}"), Vec::new());
                let forwarder =
                    self.forward_object_method(static_sym, &impl_sym, instance, types, pnames);
                self.funcs.push(forwarder);
                continue;
            }
            let f = self.lower_top_def(dd, &BTreeMap::new(), &BTreeSet::new())?;
            let (symbol, params) = (f.name.clone(), f.params.len());
            self.funcs.push(f);
            if is_entry {
                self.add_entry_point(ts, dd, &symbol, params, true)?;
            }
        }

        self.imports.truncate(outer_imports);
        self.leave_module(outer);

        if let Some(meta) = obj_meta
            && has_parents
        {
            self.lower_object_instance(&meta, obj)?;
        }
        Ok(())
    }

    fn lower_given_def(&mut self, gd: &CstNode) -> Result<(), String> {
        let idx = self.next_given_index();
        let info = extract_given_info(&self.module_path, gd, idx);
        let sym = qualified_symbol(&self.module_path, &info.name);
        if let Some(head_con) = ty_head_con(&info.result_ty)
            && let Some(csym) = self.resolve_class_by_parts(&[head_con.to_owned()])
        {
            self.fn_ret_class.insert(sym.clone(), csym);
        }

        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        let mut pnames = Vec::with_capacity(info.context.len());
        let saved_imps = self.local_implicits.len();
        let saved_tps = self.push_type_params(&info.type_params);
        let types = self.bind_types(&sym, &info.type_params, &mut env, &mut scope);
        for (pname, ty) in &info.context {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(pname)));
            if let Some(hc) = ty_head_con(ty)
                && let Some(csym) = self.resolve_class_by_parts(&[hc.to_owned()])
            {
                self.var_classes.insert(pv.clone(), csym);
            }
            self.var_tys.insert(pv.clone(), ty.clone());
            self.local_implicits.push((pv.clone(), ty.clone()));
            env.insert(
                pname.clone(),
                Binding::Val {
                    var: pv.clone(),
                    is_float: false,
                    is_array: false,
                },
            );
            scope.insert(pv.clone());
            pnames.push(pv);
        }

        let ty = self.instance_type(gd).unwrap_or(Ty::Undetermined);
        let gi = gd
            .child_rule("GivenTail")
            .and_then(|gt| gt.child_rule("GivenSig"))
            .and_then(|gs| gs.child_rule("GivenImpl"));
        let body = if let Some(gi_n) = gi {
            if gi_n.child_rule("TemplateBody").is_some()
                || gi_n.child_rule("WithTemplateBody").is_some()
            {
                let mut parent_refs = Vec::new();
                if let Some(cas) = gi_n.child_rule("ConstrApps") {
                    for ca in cas.child_rules("ConstrApp") {
                        if let Some(st1) = ca.child_rule("SimpleType1") {
                            let raw = st1.collect_text();
                            let base = raw.split('[').next().unwrap_or(&raw).trim();
                            let parts: Vec<String> = base
                                .split('.')
                                .map(|s| s.trim().to_owned())
                                .filter(|s| !s.is_empty())
                                .collect();
                            if !parts.is_empty() {
                                parent_refs.push(parts);
                            }
                        }
                    }
                } else if let Some(gt) = gi_n.child_rule("GivenType") {
                    let raw = gt.collect_text();
                    let base = raw.split('[').next().unwrap_or(&raw).trim();
                    let parts: Vec<String> = base
                        .split('.')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !parts.is_empty() {
                        parent_refs.push(parts);
                    }
                }
                let mut tstats = Vec::new();
                if let Some(tb) = gi_n.child_rule("TemplateBody").or_else(|| {
                    gi_n.child_rule("WithTemplateBody")
                        .and_then(|w| w.child_rule("TemplateBody"))
                }) && let Some(ts) = tb.child_rule("TemplateStats")
                {
                    collect_list_nodes(
                        ts,
                        "TemplateStat",
                        "TemplateMore",
                        "TemplateStats",
                        &mut tstats,
                    );
                } else if let Some(wtb) = gi_n.child_rule("WithTemplateBody")
                    && let Some(ts) = wtb.child_rule("TemplateStats")
                {
                    collect_list_nodes(
                        ts,
                        "TemplateStat",
                        "TemplateMore",
                        "TemplateStats",
                        &mut tstats,
                    );
                }
                self.lower_given_inst_impl(&sym, &ty, parent_refs, &tstats, &env, &scope)?
                    .expr
            } else if let Some(b) = gi_n.child_rule("Body") {
                self.lower_def_body(b, &env, &scope)?
            } else {
                self.reject_expr(gi_n)?.expr
            }
        } else {
            self.reject_expr(gd)?.expr
        };

        self.local_implicits.truncate(saved_imps);
        self.current_type_params = saved_tps;
        let function = self.with_types(sym, true, types, pnames, body);
        self.funcs.push(function);
        Ok(())
    }

    fn lower_given_inst_impl(
        &mut self,
        given_sym: &str,
        ty: &Ty,
        parent_refs: Vec<Vec<String>>,
        tstats: &[&CstNode],
        outer_env: &BTreeMap<String, Binding>,
        _scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cls_sym = format!("{given_sym}__inst_cls");
        let (body_fields, methods, has_body_defs) = collect_template_members(tstats);
        let mut cap_names: Vec<(String, FrontendExpr, bool, bool)> = Vec::new();
        for (raw, b) in outer_env {
            if let Binding::Val {
                var: v,
                is_float,
                is_array,
            } = b
            {
                cap_names.push((raw.clone(), var(v), *is_float, *is_array));
            }
        }
        let ctor_params: Vec<ClassFieldMeta> = cap_names
            .iter()
            .map(|(n, _, is_flt, is_arr)| ClassFieldMeta {
                name: format!("_cap_{n}"),
                is_var: false,
                is_lazy: false,
                is_float: *is_flt,
                is_array: *is_arr,
                is_str: false,
                has_init: true,
                has_default: false,
                ty: self.captured_type_text(&outer_env[n]),
            })
            .collect();

        let cls_meta = ScalaClassMeta {
            symbol: cls_sym.clone(),
            module_path: self.module_path.clone(),
            kind: ClassKind::Class,
            parent_refs,
            ctor_params,
            auxiliary: Vec::new(),
            body_fields,
            methods,
            enum_cases: Vec::new(),
            has_body_defs,
            outer_class: None,
        };
        let mut metas_owned = (*self.class_metas).clone();
        metas_owned.insert(cls_sym.clone(), cls_meta.clone());
        let prev_metas = std::mem::replace(&mut self.class_metas, Rc::new(metas_owned));
        let lin = linearized_ancestors(&cls_sym, &self.class_metas);

        self.note_captured_types(&cls_sym, outer_env);
        let extra_cap_env: Vec<(String, Binding)> = cap_names
            .iter()
            .map(|(raw, _, is_flt, is_arr)| {
                (
                    raw.clone(),
                    Binding::InstanceField {
                        owner_sym: cls_sym.clone(),
                        name: format!("_cap_{raw}"),
                        is_var: false,
                        is_float: *is_flt,
                        is_array: *is_arr,
                        is_str: false,
                        outer_depth: 0,
                    },
                )
            })
            .collect();

        self.lower_methods_for_class(&cls_meta, &lin, tstats, None, &extra_cap_env)?;
        let this_v = self.fresh.fresh("_this");
        let mut ca_pnames = vec![this_v.clone()];
        let mut ca_stmts = Vec::new();
        for cp in &cls_meta.ctor_params {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&cp.name)));
            ca_pnames.push(pv.clone());
            ca_stmts.push(vt_call(
                var(&this_v),
                vt_key_field_set(&cls_sym, &cp.name),
                vec![var(&pv)],
                Vec::new(),
                &mut self.fresh,
            ));
        }
        let ca_body = ca_stmts.into_iter().rev().fold(
            unit(), /* default: the end of the statements */
            |acc, s| {
                let tmp = self.fresh.fresh("_gca");
                let_in(tmp, s, acc)
            },
        );
        self.funcs.push(simple_fn(
            format!("{cls_sym}__ctor_args"),
            false,
            ca_pnames,
            ca_body,
        ));
        self.lower_body_init_fn(&cls_meta, &lin, tstats, None, &extra_cap_env)?;
        let cap_pvars: Vec<String> = cls_meta
            .ctor_params
            .iter()
            .map(|cp| self.fresh.fresh(&format!("_gcap_{}", clean_sym(&cp.name))))
            .collect();
        let args = cap_pvars.iter().map(var).collect();
        let params = (cap_names.iter().zip(&cap_pvars)).map(|((name, ..), v)| {
            let value = Binding::Val {
                var: v.clone(),
                is_float: false,
                is_array: false,
            };
            (name.clone(), value)
        });
        let outer = self.use_types(&params.collect());
        let inst_body = self.build_inst_expr(&cls_sym, &lin, args, ty);
        self.types = outer;
        self.funcs.push(simple_fn(
            format!("{cls_sym}__new"),
            false,
            cap_pvars,
            inst_body,
        ));

        let cap_exprs: Vec<FrontendExpr> = cap_names.into_iter().map(|(_, e, _, _)| e).collect();
        self.class_metas = prev_metas;
        Ok(TypedExpr::inst(
            app(format!("{cls_sym}__new"), cap_exprs),
            cls_sym,
        ))
    }

    fn lower_extension(&mut self, ext: &CstNode) -> Result<(), String> {
        let mut type_params = Vec::new();
        if let Some(tpc) = ext.child_rule("DefTypeParamClause") {
            let (tps, _) = extract_type_params_and_bounds(tpc);
            type_params.extend(tps);
        }
        let tp_set: BTreeSet<String> = type_params.iter().cloned().collect();
        let recv_param = ext.child_rule("DefTermParam").and_then(|dp| {
            let p = dp.child_rule("Param")?;
            let id = p.child_rule("Id").map(node_id_text)?;
            let pt = p.child_rule("ParamType");
            let ty_txt = pt.map(|n| n.collect_text()).unwrap_or_default();
            let ty = pt
                .map(|n| parse_scala_type(n, &tp_set))
                .unwrap_or(Ty::Undetermined);
            let cls = pt.and_then(|n| self.resolve_type_class_sym(n));
            Some((
                id,
                ty,
                is_float_type_text(&ty_txt),
                ty_txt.contains("Array["),
                cls,
            ))
        });

        for dd in extension_methods_of(ext) {
            let Some(mname) = dd.child_rule("Id").map(node_id_text) else {
                continue;
            };
            let sym = self.next_extension_symbol(&mname);
            let mut env = BTreeMap::new();
            let mut scope = BTreeSet::new();
            let mut pnames = Vec::new();
            let saved_imps = self.local_implicits.len();
            let saved_tps = self.push_type_params(&type_params);
            if let Some(dpc) = dd.child_rule("DefParamClauses")
                && let Some(tpc) = dpc.child_rule("DefTypeParamClause")
            {
                let (dtps, _) = extract_type_params_and_bounds(tpc);
                self.current_type_params.extend(dtps);
            }
            let types = self.bind_types(&sym, &[], &mut env, &mut scope);

            if let Some((ref rname, ref rty, r_flt, r_arr, ref r_cls)) = recv_param {
                let rv = self.fresh.fresh(&format!("_{}", clean_sym(rname)));
                if let Some(cs) = r_cls {
                    self.var_classes.insert(rv.clone(), cs.clone());
                }
                self.var_tys.insert(rv.clone(), rty.clone());
                env.insert(
                    rname.clone(),
                    Binding::Val {
                        var: rv.clone(),
                        is_float: r_flt,
                        is_array: r_arr,
                    },
                );
                scope.insert(rv.clone());
                pnames.push(rv);
            }
            for (iname, ity, i_flt, i_arr) in extract_def_implicit_params(dd) {
                let iv = self.fresh.fresh(&format!("_{}", clean_sym(&iname)));
                if let Some(hc) = ty_head_con(&ity)
                    && let Some(cs) = self.resolve_class_by_parts(&[hc.to_owned()])
                {
                    self.var_classes.insert(iv.clone(), cs);
                }
                self.var_tys.insert(iv.clone(), ity.clone());
                self.local_implicits.push((iv.clone(), ity));
                env.insert(
                    iname,
                    Binding::Val {
                        var: iv.clone(),
                        is_float: i_flt,
                        is_array: i_arr,
                    },
                );
                scope.insert(iv.clone());
                pnames.push(iv);
            }
            let params_info = dd
                .child_rule("DefParamClauses")
                .map(extract_def_params)
                .unwrap_or_default();
            let param_classes = dd
                .child_rule("DefParamClauses")
                .map(|p| self.extract_def_param_classes(p))
                .unwrap_or_default();
            let mut explicit = Vec::new();
            for (i, (pname, is_flt, is_arr)) in params_info.into_iter().enumerate() {
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                if let Some(Some(cs)) = param_classes.get(i) {
                    self.var_classes.insert(pv.clone(), cs.clone());
                }
                env.insert(
                    pname,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: is_flt,
                        is_array: is_arr,
                    },
                );
                scope.insert(pv.clone());
                pnames.push(pv.clone());
                explicit.push(pv);
            }
            self.note_param_types(dd, &explicit);
            let body = if let Some(b) = dd.child_rule("Body") {
                self.lower_def_body(b, &env, &scope)?
            } else {
                self.reject_expr(dd)?.expr
            };
            self.local_implicits.truncate(saved_imps);
            self.current_type_params = saved_tps;
            let function = self.with_types(sym, true, types, pnames, body);
            self.funcs.push(function);
        }
        Ok(())
    }

    /// The symbol of the next method of an `extension` in the module.
    pub(crate) fn next_extension_symbol(&mut self, name: &str) -> String {
        let index = self.ext_counter;
        self.ext_counter += 1;
        qualified_symbol(&self.module_path, &format!("_ext_{index}_{name}"))
    }

    pub(crate) fn next_given_index(&mut self) -> usize {
        self.given_counter += 1;
        self.given_counter - 1
    }

    fn push_type_params(&mut self, extra: &[String]) -> BTreeSet<String> {
        let saved = self.current_type_params.clone();
        self.current_type_params.extend(extra.iter().cloned());
        saved
    }

    pub(crate) fn push_def_type_params(&mut self, dd: &CstNode) -> BTreeSet<String> {
        let saved = self.current_type_params.clone();
        if let Some(dpc) = dd.child_rule("DefParamClauses")
            && let Some(tpc) = dpc.child_rule("DefTypeParamClause")
        {
            let (dtps, _) = extract_type_params_and_bounds(tpc);
            self.current_type_params.extend(dtps);
        }
        saved
    }

    fn resolve_implicit_for(&self, target_ty: &Ty, node: &CstNode) -> Result<ResolvedDict, String> {
        let mut current_scopes: Vec<ModulePath> =
            self.scopes.iter().map(|s| s.path.clone()).collect();
        if !current_scopes.contains(&self.module_path) {
            current_scopes.push(self.module_path.clone());
        }
        let mut imported_modules = Vec::new();
        for item in &self.imports {
            match item {
                ImportItem::Wildcard { module, .. } => imported_modules.push(module.clone()),
                ImportItem::Named {
                    member_of: Some(m), ..
                } => imported_modules.push(m.clone()),
                ImportItem::Named {
                    target: Some(t), ..
                } => imported_modules.push(t.clone()),
                _ => {}
            }
        }
        let resolve = |imported: &[ModulePath]| {
            resolve_implicit(
                target_ty,
                &self.local_implicits,
                &current_scopes,
                imported,
                &self.given_cands,
                &self.env,
                node,
                0,
            )
        };
        resolve(&imported_modules).or_else(|err| {
            // The instances of `Ordering` need no import: in Scala they are in its companion.
            let of_library = ty_head_con(target_ty).is_some_and(|head| {
                head == "Ordering"
                    && self
                        .resolve_class_by_parts(&[head.to_owned()])
                        .is_none_or(|class| class == "scala__math__Ordering")
            });
            if !of_library {
                return Err(err);
            }
            imported_modules.push(ModulePath::from_dotted("scala.math"));
            resolve(&imported_modules).map_err(|_| err)
        })
    }

    fn emit_resolved_dict(&mut self, dict: &ResolvedDict) -> TypedExpr {
        match dict {
            ResolvedDict::LocalVar(v) => TypedExpr {
                expr: var(v),
                is_float: false,
                is_array: false,
                is_str: false,
                is_fn: false,
                class_sym: self.var_classes.get(v).cloned(),
                ty: self.var_tys.get(v).cloned().unwrap_or(Ty::Undetermined),
                full: Ty::Undetermined,
            },
            ResolvedDict::Call {
                symbol,
                is_val: _,
                types,
                args,
            } => {
                let arg_exprs: Vec<FrontendExpr> = args
                    .iter()
                    .map(|a| self.emit_resolved_dict(a).expr)
                    .collect();
                let cs = self.fn_ret_class.get(symbol).cloned().or_else(|| {
                    self.given_cands
                        .iter()
                        .find(|c| &c.symbol == symbol)
                        .and_then(|c| ty_head_con(&c.result_ty))
                        .and_then(|h| self.resolve_class_by_parts(&[h.to_owned()]))
                });
                let ty = self
                    .given_cands
                    .iter()
                    .find(|c| &c.symbol == symbol)
                    .map(|c| c.result_ty.clone())
                    .unwrap_or(Ty::Undetermined);
                TypedExpr {
                    expr: self.call_with(types.clone(), symbol, arg_exprs),
                    is_float: false,
                    is_array: false,
                    is_str: false,
                    is_fn: false,
                    class_sym: cs,
                    ty,
                    full: Ty::Undetermined,
                }
            }
            ResolvedDict::NotGivenDummy => TypedExpr::scalar(unit()), // default: `NotGiven` has no members
        }
    }

    fn wrap_sam_inst(
        &mut self,
        meta: &ScalaClassMeta,
        method_name: &str,
        arity: usize,
        fn_expr: FrontendExpr,
    ) -> FrontendExpr {
        let fn_var = self.fresh.fresh("_samfn");
        let this_p = self.fresh.fresh("_samt");
        let arg_ps: Vec<String> = (0..arity)
            .map(|k| self.fresh.fresh(&format!("_sa{k}")))
            .collect();
        let mut bridge_params = vec![fn_var.clone(), this_p];
        bridge_params.extend(arg_ps.iter().cloned());
        let bridge_sym = self.fresh.fresh("_sam_bridge");
        let call_args: Vec<FrontendExpr> = arg_ps.iter().map(var).collect();
        self.funcs.push(simple_fn(
            &bridge_sym,
            false,
            bridge_params,
            call_function(var(&fn_var), call_args),
        ));

        let mid_v = self.fresh.fresh("_smid");
        let cap_fn = self.fresh.fresh("_scfn");
        let mut cscope = BTreeSet::new();
        cscope.insert(cap_fn.clone());
        let no_member = self.stop_without_member(&meta.symbol);
        let is_method = self.is_method(&linearized_ancestors(&meta.symbol, &self.class_metas));
        let vt_body = if_else(
            prim(
                PrimOp::Eq,
                vec![var(&mid_v), int(vt_key_method(method_name) as i64)],
            ),
            mimoid_lang_common::ir::closure(&bridge_sym, vec![var(&cap_fn)]),
            if_else(
                prim(PrimOp::Eq, vec![var(&mid_v), int(i64::from(VT_IS))]),
                is_method,
                no_member,
            ),
        );
        let vt_clo = self.lift_closure(vec![mid_v], vt_body, &cscope);
        let_in(
            cap_fn,
            fn_expr,
            make_con(
                TAG_INST,
                "_Inst",
                vec![vt_clo, int(ctor_hash(&meta.symbol) as i64)],
            ),
        )
    }

    fn sam_info_of_ty(&self, ty: &Ty) -> Option<(ScalaClassMeta, ClassMethodMeta)> {
        let head = ty_head_con(ty)?;
        let csym = self.resolve_class_by_parts(&[head.to_owned()])?;
        let meta = self.class_metas.get(&csym)?;
        if !matches!(meta.kind, ClassKind::Trait | ClassKind::Class) {
            return None;
        }
        let abs: Vec<&ClassMethodMeta> = meta.methods.iter().filter(|m| m.is_abstract).collect();
        if abs.len() == 1 {
            Some((meta.clone(), abs[0].clone()))
        } else {
            None
        }
    }

    /// `new Array[T](len)`: a negative length throws `NegativeArraySizeException` (ADR 0258).
    fn lower_array_new(&mut self, len: FrontendExpr, elem: &Ty) -> FrontendExpr {
        // default: the elements of a new array are zero, `false` or `null`
        let zero = match elem.head_con() {
            Some("Double" | "Float") => float_lit(0.0),
            Some("Boolean") => bool_lit(false), // default: as above
            _ => int(0),                        // default: as above
        };
        if matches!(len, FrontendExpr::IntLit(n) if n >= 0) {
            return prim(PrimOp::ArrayNew, vec![len, zero]);
        }
        let n = self.fresh.fresh("_len");
        let msg = prim(PrimOp::IntToStr, vec![var(&n)]);
        let class = ["scala", "NegativeArraySizeException"].map(str::to_owned);
        let exception = match self.resolve_class_by_parts(&class) {
            Some(csym) => app(format!("{csym}__new"), vec![msg]),
            None => msg,
        };
        let body = if_else(
            prim(PrimOp::Lt, vec![var(&n), int(0)]), // default: a length below 0
            throw_expr(exception),
            prim(PrimOp::ArrayNew, vec![var(&n), zero]),
        );
        let_in(n, len, body)
    }

    fn resolve_class_by_parts(&self, parts: &[String]) -> Option<String> {
        if parts.is_empty() {
            return None;
        }
        // Check nested classes of current class, its ancestors, and enclosing classes' ancestors first (ADR 0485).
        let mut cur_cls = self.current_class.clone();
        while let Some(cls) = cur_cls {
            for anc in linearized_ancestors(&cls, &self.class_metas) {
                if let Some(meta) = self.class_metas.get(&anc)
                    && let Some(hit) = exact_nested_class(meta, parts, &self.class_metas)
                {
                    return Some(hit);
                }
            }
            cur_cls = self
                .class_metas
                .get(&cls)
                .and_then(|m| m.outer_class.clone());
        }
        for s in self.scopes.iter().rev() {
            if let Some(hit) = resolve_parent_symbol(&s.path, parts, &self.class_metas) {
                return Some(hit);
            }
        }
        if let Some(hit) = resolve_parent_symbol(&ModulePath::default(), parts, &self.class_metas) {
            return Some(hit);
        }
        for item in &self.imports {
            match item {
                ImportItem::Named {
                    local,
                    name,
                    member_of: Some(m),
                    ..
                } if local == &parts[0] && parts.len() == 1 => {
                    let sym = qualified_symbol(m, name);
                    if self.class_metas.contains_key(&sym) {
                        return Some(sym);
                    }
                }
                ImportItem::Wildcard { module, hidden } if !hidden.contains(&parts[0]) => {
                    if let Some(hit) = resolve_parent_symbol(module, parts, &self.class_metas) {
                        return Some(hit);
                    }
                }
                _ => {}
            }
        }
        // These names need no import.
        let class = match parts.join(".").as_str() {
            "BigInt" | "scala.BigInt" | "scala.math.BigInt" | "math.BigInt" => BIG_INT,
            "Either" | "scala.Either" | "scala.util.Either" => "scala__Either",
            "Range" | "scala.Range" | "scala.collection.immutable.Range" => RANGE,
            "Vector" | "scala.Vector" | "scala.collection.immutable.Vector" => VECTOR,
            "Map" | "scala.Map" | "scala.collection.Map" | "scala.collection.immutable.Map" => {
                IMMUT_MAP
            }
            "Set" | "scala.Set" | "scala.collection.Set" | "scala.collection.immutable.Set" => {
                IMMUT_SET
            }
            "Iterator" | "scala.Iterator" | "scala.collection.Iterator" => ITERATOR,
            "Iterable" | "scala.Iterable" | "scala.collection.Iterable" => ITERABLE,
            "LazyList" | "scala.collection.immutable.LazyList" => LAZY_LIST,
            "MapView" | "scala.collection.immutable.MapView" => {
                "scala__collection__immutable__MapView"
            }
            "ArraySeq" | "scala.collection.immutable.ArraySeq" => ARRAY_SEQ,
            "mutable.Map" | "scala.collection.mutable.Map" => MUT_MAP,
            _ => return None,
        };
        (self.class_metas.contains_key(class)).then(|| class.to_owned())
    }

    /// The exception of the embedded library that `parts` names without an import.
    fn library_exception(&self, parts: &[String]) -> Option<String> {
        library_exception(parts, &self.class_metas)
    }

    fn resolve_baos(&self, parts: &[String]) -> Option<String> {
        for cand in self.expand_stdlib_candidates(parts) {
            let sym = match cand.join(".").as_str() {
                "java.io.ByteArrayOutputStream" => BAOS,
                "java.io.Writer" => WRITER,
                "java.io.OutputStreamWriter" => OUTPUT_STREAM_WRITER,
                "java.io.BufferedWriter" => BUFFERED_WRITER,
                "java.io.PrintWriter" => PRINT_WRITER,
                "java.util.concurrent.atomic.AtomicLong" => ATOMIC_LONG,
                "java.nio.ByteBuffer" => BYTE_BUFFER,
                "java.nio.file.Path" => JPATH,
                "java.util.Random" => RANDOM,
                "java.util.Iterator" => JITERATOR,
                "java.lang.Iterable" => JITERABLE,
                "java.util.List" => JLIST,
                "java.util.Set" => JSET,
                "java.util.Enumeration" => JENUMERATION,
                _ => continue,
            };
            if self.class_metas.contains_key(sym) {
                return Some(sym.to_owned());
            }
        }
        None
    }

    /// The class that a parent reference names.
    pub(crate) fn parent_class(&self, parts: &[String]) -> Option<String> {
        self.resolve_class_by_parts(parts)
            .or_else(|| resolve_parent(&self.module_path, parts, &self.class_metas))
    }

    fn resolve_nested_in_ancestors(&self, owner_sym: &str, name: &str) -> Option<String> {
        let parts = [name.to_owned()];
        for anc in linearized_ancestors(owner_sym, &self.class_metas) {
            if let Some(meta) = self.class_metas.get(&anc)
                && let Some(hit) = exact_nested_class(meta, &parts, &self.class_metas)
            {
                return Some(hit);
            }
        }
        None
    }

    /// Resolve `new r.Inner` or `new a.b.Inner` where the prefix is a value expression (ADR 0485).
    fn resolve_value_new_target(
        &mut self,
        ty_parts: &[String],
        env: &BTreeMap<String, Binding>,
        nb: &CstNode,
        node: &CstNode,
    ) -> Result<Option<(String, FrontendExpr)>, String> {
        let Some((inner_name, prefix)) = ty_parts.split_last() else {
            return Ok(None);
        };
        if prefix.is_empty() {
            return Ok(None);
        }
        let (mut cur, consumed) = if prefix[0] == "this" {
            let Some(this_v) = self.current_this.clone() else {
                return Ok(None);
            };
            (
                TypedExpr {
                    expr: var(&this_v),
                    is_float: false,
                    is_array: false,
                    is_str: false,
                    is_fn: false,
                    class_sym: self.current_class.clone(),
                    ty: Ty::Undetermined,
                    full: Ty::Undetermined,
                },
                1usize,
            )
        } else if prefix.get(1).map(String::as_str) == Some("this") {
            let Some(b) = env.get(&this_of(&prefix[0])) else {
                return Ok(None);
            };
            let mut this = self.eval_binding(b);
            if this.class_sym.is_none() {
                this.class_sym = this
                    .ty
                    .head_con()
                    .filter(|c| self.class_metas.contains_key(*c))
                    .map(str::to_owned)
                    .or_else(|| self.resolve_class_by_parts(&[prefix[0].clone()]));
            }
            (this, 2usize)
        } else if let Some(b) = env.get(&prefix[0]) {
            let mut val = self.eval_binding(b);
            if val.class_sym.is_none()
                && let Some(hc) = val.ty.head_con()
            {
                val.class_sym = self
                    .class_metas
                    .contains_key(hc)
                    .then(|| hc.to_owned())
                    .or_else(|| self.resolve_class_by_parts(&[hc.to_owned()]));
            }
            (val, 1usize)
        } else if let Ok(Some(n)) = self.resolve_name(&prefix[0], is_value_kind, node)
            && !n.symbol.ends_with("__new")
            && !self.class_metas.contains_key(&n.symbol)
            && !matches!(n.kind, NameKind::Constructor { .. })
        {
            (self.value_of_resolved_checked(&n, node)?, 1usize)
        } else if prefix.len() >= 2
            && let Some((n, used)) = self.resolve_qualified(prefix, is_value_kind)
            && !n.symbol.ends_with("__new")
            && !self.class_metas.contains_key(&n.symbol)
            && !matches!(n.kind, NameKind::Constructor { .. })
        {
            (self.value_of_resolved_checked(&n, node)?, used)
        } else {
            return Ok(None);
        };
        for seg in &prefix[consumed..] {
            let owner_cls = cur.class_sym.clone();
            cur = self.lower_property(cur, seg, node)?;
            if cur.class_sym.is_none()
                && let Some(hc) = cur.ty.head_con()
                && let Some(oc) = owner_cls
            {
                cur.class_sym = self.resolve_nested_in_ancestors(&oc, hc);
            }
        }
        let target_ty = self.instance_type(nb);
        let prefix_csym = cur
            .class_sym
            .clone()
            .or_else(|| {
                cur.ty.head_con().and_then(|hc| {
                    self.class_metas
                        .contains_key(hc)
                        .then(|| hc.to_owned())
                        .or_else(|| self.resolve_class_by_parts(&[hc.to_owned()]))
                })
            })
            .or_else(|| {
                target_ty
                    .as_ref()
                    .and_then(|t| t.head_con())
                    .and_then(|tsym| self.class_metas.get(tsym))
                    .and_then(|m| m.outer_class.clone())
            });
        let Some(prefix_csym) = prefix_csym else {
            return Ok(None);
        };
        let Some(csym) = self.resolve_nested_in_ancestors(&prefix_csym, inner_name) else {
            return Ok(None);
        };
        Ok(Some((csym, cur.expr)))
    }

    fn is_library_exception(&self, class: &str) -> bool {
        class.starts_with("scala__") && is_throwable(class, &self.class_metas)
    }

    fn resolve_type_class_sym(&self, ty_node: &CstNode) -> Option<String> {
        let raw = ty_node.collect_text();
        let base = raw.split('[').next().unwrap_or(&raw).trim();
        let parts: Vec<String> = base
            .split('.')
            .map(|p| p.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        self.resolve_class_by_parts(&parts)
            .or_else(|| self.library_exception(&parts))
            .or_else(|| self.resolve_baos(&parts))
    }

    fn extract_def_param_classes(&self, dpc: &CstNode) -> Vec<Option<String>> {
        let mut out = Vec::new();
        for clause in dpc.child_rules("DefTermClause") {
            if is_implicit_term_clause(clause) {
                continue;
            }
            for dp in clause.find_all("DefTermParam") {
                if let Some(p) = dp.child_rule("Param")
                    && p.child_rule("Id").is_some()
                {
                    out.push(
                        p.child_rule("ParamType")
                            .and_then(|pt| self.resolve_type_class_sym(pt)),
                    );
                }
            }
        }
        out
    }

    /// The right side of `val` or `var`. `var x: T = _` starts with the zero of `T`.
    fn lower_initializer(
        &mut self,
        pd: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(body) = pd.child_rule("Body") else {
            return self.reject_expr(pd);
        };
        if body.collect_text().trim() != "_" {
            return self.lower_body(body, env, scope);
        }
        let ty = pd
            .child_rule("Type")
            .map(|t| t.collect_text())
            .unwrap_or_default();
        Ok(match ty.trim() {
            t if is_float_type_text(t) => TypedExpr::float(float_lit(0.0)),
            "Boolean" => TypedExpr::boolean(bool_lit(false)), // default: `_`
            _ => TypedExpr::scalar(int(0)),                   // default: `0` or `null`
        })
    }

    fn lower_module_patdef(
        &mut self,
        _stat: &CstNode,
        _def: &CstNode,
        pd: &CstNode,
    ) -> Result<(), String> {
        let rhs = self.lower_initializer(pd, &BTreeMap::new(), &BTreeSet::new())?;
        let mut is_flt = rhs.is_float;
        let mut ret_cls = rhs.class_sym.clone();
        if let Some(t) = pd.child_rule("Type") {
            if is_float_type_text(&t.collect_text()) {
                is_flt = true;
            }
            if ret_cls.is_none() {
                ret_cls = self.resolve_type_class_sym(t);
            }
        }

        if let Some(ids_n) = pd.child_rule("Ids") {
            let ids: Vec<String> = ids_n
                .child_rules("Id")
                .into_iter()
                .map(node_id_text)
                .collect();
            if ids.len() == 1 {
                let raw = &ids[0];
                let sym = qualified_symbol(&self.module_path, raw);
                self.fn_ret_float.insert(sym.clone(), is_flt);
                if let Some(ref cs) = ret_cls {
                    self.fn_ret_class.insert(sym.clone(), cs.clone());
                }
                let init_sym = format!("{sym}{VAL_INIT_SUFFIX}");
                self.funcs
                    .push(simple_fn(&init_sym, false, Vec::new(), rhs.expr));
                self.funcs
                    .push(simple_fn(sym, true, Vec::new(), app(init_sym, Vec::new())));
                return Ok(());
            }
            let pat_sym = self.fresh.fresh("_mpat");
            let pat_init = format!("{pat_sym}{VAL_INIT_SUFFIX}");
            self.funcs
                .push(simple_fn(&pat_init, false, Vec::new(), rhs.expr));
            self.funcs.push(simple_fn(
                &pat_sym,
                false,
                Vec::new(),
                app(pat_init, Vec::new()),
            ));
            for raw in ids {
                let sym = qualified_symbol(&self.module_path, &raw);
                self.fn_ret_float.insert(sym.clone(), is_flt);
                let init_sym = format!("{sym}{VAL_INIT_SUFFIX}");
                self.funcs.push(simple_fn(
                    &init_sym,
                    false,
                    Vec::new(),
                    app(&pat_sym, Vec::new()),
                ));
                self.funcs
                    .push(simple_fn(sym, true, Vec::new(), app(init_sym, Vec::new())));
            }
            return Ok(());
        }

        if let Some(p2) = pd.child_rule("Pattern2") {
            let pat = self.lower_pattern2(p2)?;
            let names = patdef_bound_names(pd);
            let ty = rhs.known_type();
            let is_written_tuple = is_tuple(&rhs.expr);
            let init = if names.is_empty() {
                self.pattern_part(p2, &pat, None, rhs.expr, &ty, is_written_tuple)
            } else {
                rhs.expr
            };
            let pat_sym = self.fresh.fresh("_mpat");
            let pat_init = format!("{pat_sym}{VAL_INIT_SUFFIX}");
            self.funcs
                .push(simple_fn(&pat_init, false, Vec::new(), init));
            self.funcs.push(simple_fn(
                &pat_sym,
                false,
                Vec::new(),
                app(pat_init, Vec::new()),
            ));
            for raw in names {
                let sym = qualified_symbol(&self.module_path, &raw);
                let value = app(&pat_sym, Vec::new());
                let part = self.pattern_part(p2, &pat, Some(raw), value, &ty, is_written_tuple);
                let init_sym = format!("{sym}{VAL_INIT_SUFFIX}");
                self.funcs
                    .push(simple_fn(&init_sym, false, Vec::new(), part));
                self.funcs
                    .push(simple_fn(sym, true, Vec::new(), app(init_sym, Vec::new())));
            }
        }
        Ok(())
    }

    /// What `name` stands for in `val pat = value`, or `()` for a pattern without names.
    fn pattern_part(
        &mut self,
        node: &CstNode,
        pat: &Pat,
        name: Option<String>,
        value: FrontendExpr,
        ty: &Ty,
        is_written_tuple: bool,
    ) -> FrontendExpr {
        let sv = self.fresh.fresh("_mps");
        let scope = BTreeSet::from([sv.clone()]);
        let arm: PatArm<'_> = (
            pat.clone(),
            None,
            Box::new(move |pat_env, _, _| {
                let part = name.and_then(|name| pat_env.get(&name).map(var));
                part.unwrap_or_else(unit) // default: the pattern binds each name
            }),
        );
        let matched = Matched {
            var: &sv,
            ty: ty.clone(),
            is_written_tuple,
            at: node,
        };
        let fail = self.match_error(&matched, &scope);
        let none = BTreeMap::new();
        let part = compile_pat_arms_or(&sv, vec![arm], fail, &none, &scope, &mut self.fresh);
        let_in(sv, value, part)
    }

    fn lower_block_patdef(
        &mut self,
        stat: &CstNode,
        def: &CstNode,
        pd: &CstNode,
        rest: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let is_var = stat_has_keyword(def, "var");
        let is_lazy = stat_has_keyword(stat, "lazy");

        if is_lazy
            && pd
                .child_rule("Ids")
                .is_none_or(|i| i.child_rules("Id").len() != 1)
        {
            return self.reject_expr(pd);
        }
        if is_lazy && let Some(ids_n) = pd.child_rule("Ids") {
            let ids: Vec<String> = ids_n
                .child_rules("Id")
                .into_iter()
                .map(node_id_text)
                .collect();
            if let Some(raw) = ids.first() {
                let init_v = self.fresh.fresh("_lzp");
                let mut init_scope = scope.clone();
                init_scope.insert(init_v.clone());
                let rhs = self.inside(Place::Closure, |ctx| {
                    ctx.lower_initializer(pd, env, &init_scope)
                })?;
                let mut is_flt = rhs.is_float;
                if let Some(t) = pd.child_rule("Type")
                    && is_float_type_text(&t.collect_text())
                {
                    is_flt = true;
                }
                let init_clo = self.lift_closure(vec![init_v], rhs.expr, scope);
                let cell = self.fresh.fresh(&format!("_lz_{}", clean_sym(raw)));
                let ty = pd
                    .child_rule("Type")
                    .map_or(rhs.ty, |t| parse_scala_type(t, &self.current_type_params));
                if let Some(ty) = self.library_ty(ty) {
                    self.var_tys.insert(cell.clone(), ty);
                }
                let clo_var = self.fresh.fresh("_lzclo");
                let mut env2 = env.clone();
                let mut scope2 = scope.clone();
                scope2.insert(cell.clone());
                scope2.insert(clo_var.clone());
                env2.insert(
                    raw.clone(),
                    Binding::LazyVal {
                        cell: cell.clone(),
                        init_clo: clo_var.clone(),
                        is_float: is_flt,
                        is_array: rhs.is_array,
                    },
                );
                let tail = self.lower_block_stats(rest, &env2, &scope2)?;
                let is_str = tail.is_text();
                let body = let_in(
                    clo_var,
                    init_clo,
                    let_in(
                        cell,
                        prim(PrimOp::RefNew, vec![make_con(TAG_NONE, "None", Vec::new())]),
                        tail.expr,
                    ),
                );
                return Ok(TypedExpr {
                    is_str,
                    expr: body,
                    is_float: tail.is_float,
                    is_array: tail.is_array,
                    is_fn: tail.is_fn,
                    class_sym: tail.class_sym,
                    ty: tail.ty,
                    full: Ty::Undetermined,
                });
            }
        }

        let rhs = self.lower_initializer(pd, env, scope)?;
        let mut is_flt = rhs.is_float;
        let mut cls_sym = rhs.class_sym.clone();
        let mut val_ty = rhs.ty.clone();
        if let Some(t) = pd.child_rule("Type") {
            if is_float_type_text(&t.collect_text()) {
                is_flt = true;
            }
            if cls_sym.is_none() {
                cls_sym = self.resolve_type_class_sym(t);
            }
            let ann_ty = parse_scala_type(t, &self.current_type_params);
            if ann_ty != Ty::Undetermined {
                val_ty = ann_ty;
            }
        }

        if let Some(ids_n) = pd.child_rule("Ids") {
            let ids: Vec<String> = ids_n
                .child_rules("Id")
                .into_iter()
                .map(node_id_text)
                .collect();
            if ids.len() == 1 {
                let raw = &ids[0];
                let vn = self.fresh.fresh(&format!("_{}", clean_sym(raw)));
                if let Some(cs) = cls_sym {
                    self.var_classes.insert(vn.clone(), cs);
                }
                if val_ty != Ty::Undetermined {
                    self.var_tys.insert(vn.clone(), val_ty);
                }
                let mut env2 = env.clone();
                let mut scope2 = scope.clone();
                scope2.insert(vn.clone());
                let bind_val = if is_var {
                    env2.insert(
                        raw.clone(),
                        Binding::MutCell {
                            cell: vn.clone(),
                            is_float: is_flt,
                            is_array: rhs.is_array,
                        },
                    );
                    prim(PrimOp::RefNew, vec![rhs.expr])
                } else {
                    env2.insert(
                        raw.clone(),
                        Binding::Val {
                            var: vn.clone(),
                            is_float: is_flt,
                            is_array: rhs.is_array,
                        },
                    );
                    rhs.expr
                };
                let tail = self.lower_block_stats(rest, &env2, &scope2)?;
                return Ok(TypedExpr {
                    is_str: tail.is_text(),
                    expr: let_in(vn, bind_val, tail.expr),
                    is_float: tail.is_float,
                    is_array: tail.is_array,
                    is_fn: tail.is_fn,
                    class_sym: tail.class_sym,
                    ty: tail.ty,
                    full: Ty::Undetermined,
                });
            }
            if !ids.is_empty() {
                let rhs_v = self.fresh.fresh("_mrhs");
                let mut env2 = env.clone();
                let mut scope2 = scope.clone();
                scope2.insert(rhs_v.clone());
                let mut lets = vec![(rhs_v.clone(), rhs.expr)];
                for raw in ids {
                    let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                    if let Some(ref cs) = cls_sym {
                        self.var_classes.insert(vn.clone(), cs.clone());
                    }
                    scope2.insert(vn.clone());
                    let bval = if is_var {
                        env2.insert(
                            raw,
                            Binding::MutCell {
                                cell: vn.clone(),
                                is_float: is_flt,
                                is_array: rhs.is_array,
                            },
                        );
                        prim(PrimOp::RefNew, vec![var(&rhs_v)])
                    } else {
                        env2.insert(
                            raw,
                            Binding::Val {
                                var: vn.clone(),
                                is_float: is_flt,
                                is_array: rhs.is_array,
                            },
                        );
                        var(&rhs_v)
                    };
                    lets.push((vn, bval));
                }
                let tail = self.lower_block_stats(rest, &env2, &scope2)?;
                let is_str = tail.is_text();
                let expr = lets
                    .into_iter()
                    .rev()
                    .fold(tail.expr, |acc, (k, v)| let_in(k, v, acc));
                return Ok(TypedExpr {
                    is_str,
                    expr,
                    is_float: tail.is_float,
                    is_array: tail.is_array,
                    is_fn: tail.is_fn,
                    class_sym: tail.class_sym,
                    ty: tail.ty,
                    full: Ty::Undetermined,
                });
            }
        }

        if let Some(p2) = pd.child_rule("Pattern2") {
            let pat = self.lower_pattern2(p2)?;
            let mut pat_tys = BTreeMap::new();
            let rhs_ty = if rhs.ty != Ty::Undetermined {
                rhs.ty.clone()
            } else {
                rhs.known_type()
            };
            self.collect_pat_var_tys(&pat, &rhs_ty, &mut pat_tys);
            let sv = self.fresh.fresh("_ps");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let env_c = env.clone();
            let rest_vec: Vec<CstNode> = rest.iter().map(|n| (*n).clone()).collect();
            let mut sub = self.snapshot();
            let arm: PatArm<'_> = (
                pat,
                None,
                Box::new(move |pat_env, pat_scope, fr| {
                    let mut env2 = env_c;
                    for (raw, pv) in pat_env {
                        let vty = pat_tys.get(raw).cloned().unwrap_or(Ty::Undetermined);
                        let is_float = is_float_type_text(vty.head_con().unwrap_or_default());
                        let is_array = vty.head_con() == Some("Array");
                        if vty != Ty::Undetermined {
                            sub.var_tys.insert(pv.clone(), vty.clone());
                        }
                        if let Some(hc) = vty.head_con()
                            && !is_primitive_type(&vty)
                            && let Some(cs) = sub.resolve_class_by_parts(&[hc.to_owned()])
                        {
                            sub.var_classes.insert(pv.clone(), cs);
                        }
                        env2.insert(
                            raw.clone(),
                            Binding::Val {
                                var: pv.clone(),
                                is_float,
                                is_array,
                            },
                        );
                    }
                    let rest_refs: Vec<&CstNode> = rest_vec.iter().collect();
                    sub.fresh = fr.clone();
                    let res = sub.lower_block_stats(&rest_refs, &env2, pat_scope);
                    let expr_res = res.as_ref().map(|t| t.expr.clone()).map_err(|e| e.clone());
                    sub.finish_arm(fr, expr_res, unit()) // default: after an error
                }),
            );
            let matched = Matched {
                var: &sv,
                ty: rhs.known_type(),
                is_written_tuple: is_tuple(&rhs.expr),
                at: p2,
            };
            let fail = self.match_error(&matched, &s2);
            let none = BTreeMap::new();
            let match_e = compile_pat_arms_or(&sv, vec![arm], fail, &none, &s2, &mut self.fresh);
            self.drain_arms()?;
            return Ok(TypedExpr::scalar(let_in(sv, rhs.expr, match_e)));
        }

        self.reject_expr(pd)
    }

    fn populate_outer_member_env(
        &self,
        class_sym: &str,
        include_self_layer: bool,
        env: &mut BTreeMap<String, Binding>,
    ) {
        let mut chain: Vec<(String, usize)> = Vec::new();
        let mut cur = class_sym.to_owned();
        let mut depth = if include_self_layer {
            chain.push((cur.clone(), 0));
            1usize
        } else {
            1usize
        };
        while let Some(outer_sym) = self
            .class_metas
            .get(&cur)
            .and_then(|m| m.outer_class.clone())
        {
            chain.push((outer_sym.clone(), depth));
            cur = outer_sym;
            depth += 1;
        }
        for (layer_sym, layer_depth) in chain.into_iter().rev() {
            let layer_lin = linearized_ancestors(&layer_sym, &self.class_metas);
            for anc_sym in layer_lin.iter().rev() {
                let anc_name =
                    symbol_name(anc_sym.strip_suffix(OBJ_META_SUFFIX).unwrap_or(anc_sym));
                env.insert(
                    this_of(&anc_name),
                    Binding::OuterThis {
                        class_sym: anc_sym.clone(),
                        depth: layer_depth,
                    },
                );
                let Some(meta) = self.class_metas.get(anc_sym) else {
                    continue;
                };
                for f in meta.ctor_params.iter().chain(meta.body_fields.iter()) {
                    env.insert(
                        f.name.clone(),
                        Binding::InstanceField {
                            owner_sym: anc_sym.clone(),
                            name: f.name.clone(),
                            is_var: f.is_var,
                            is_float: f.is_float,
                            is_array: f.is_array,
                            is_str: f.is_str,
                            outer_depth: layer_depth,
                        },
                    );
                }
                for m in &meta.methods {
                    env.insert(
                        m.name.clone(),
                        Binding::InstanceMethod {
                            name: m.name.clone(),
                            ret_float: m.ret_float,
                            outer_depth: layer_depth,
                        },
                    );
                }
            }
        }
    }

    fn outer_receiver(&mut self, depth: usize) -> Option<(FrontendExpr, String)> {
        let mut cur_cls = self.current_class.clone()?;
        let mut expr = var(self.current_this.as_deref()?);
        for _ in 0..depth {
            let outer_sym = self
                .class_metas
                .get(&cur_cls)
                .and_then(|m| m.outer_class.clone())?;
            expr = vt_call(
                expr,
                vt_key_field_get(&cur_cls, OUTER_FIELD),
                Vec::new(),
                Vec::new(),
                &mut self.fresh,
            );
            cur_cls = outer_sym;
        }
        Some((expr, cur_cls))
    }

    fn find_enclosing_instance_from(
        &mut self,
        start_cls: String,
        mut expr: FrontendExpr,
        req_outer: &str,
    ) -> Option<FrontendExpr> {
        let mut cur_cls = Some(start_cls);
        while let Some(cls) = cur_cls {
            if linearized_ancestors(&cls, &self.class_metas)
                .iter()
                .any(|anc| anc == req_outer)
            {
                return Some(expr);
            }
            let next_outer = self
                .class_metas
                .get(&cls)
                .and_then(|m| m.outer_class.clone())?;
            expr = vt_call(
                expr,
                vt_key_field_get(&cls, OUTER_FIELD),
                Vec::new(),
                Vec::new(),
                &mut self.fresh,
            );
            cur_cls = Some(next_outer);
        }
        None
    }

    fn resolve_enclosing_instance(
        &mut self,
        req_outer: &str,
        env: &BTreeMap<String, Binding>,
    ) -> Option<FrontendExpr> {
        if let (Some(cur_cls), Some(cur_this)) =
            (self.current_class.clone(), self.current_this.clone())
            && let Some(expr) =
                self.find_enclosing_instance_from(cur_cls, var(&cur_this), req_outer)
        {
            return Some(expr);
        }
        let req_name = symbol_name(req_outer.strip_suffix(OBJ_META_SUFFIX).unwrap_or(req_outer));
        if let Some(b) = env.get(&this_of(&req_name)) {
            return Some(self.eval_binding(b).expr);
        }
        None
    }

    fn build_class_member_env(
        &self,
        class_sym: &str,
        this_var: &str,
        self_alias: Option<&str>,
        lin: &[String],
    ) -> (BTreeMap<String, Binding>, BTreeSet<String>) {
        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        scope.insert(this_var.to_owned());
        self.populate_outer_member_env(class_sym, false, &mut env);
        let self_name = symbol_name(class_sym.strip_suffix(OBJ_META_SUFFIX).unwrap_or(class_sym));
        for name in ["this".to_owned(), this_of(&self_name)] {
            env.insert(
                name,
                Binding::Val {
                    var: this_var.to_owned(),
                    is_float: false,
                    is_array: false,
                },
            );
        }
        if let Some(alias) = self_alias {
            env.insert(
                alias.to_owned(),
                Binding::Val {
                    var: this_var.to_owned(),
                    is_float: false,
                    is_array: false,
                },
            );
        }
        // Register fields/methods from base to most-derived so overrides win.
        for anc_sym in lin.iter().rev() {
            let Some(meta) = self.class_metas.get(anc_sym) else {
                continue;
            };
            for f in meta.ctor_params.iter().chain(meta.body_fields.iter()) {
                env.insert(
                    f.name.clone(),
                    Binding::InstanceField {
                        owner_sym: anc_sym.clone(),
                        name: f.name.clone(),
                        is_var: f.is_var,
                        is_float: f.is_float,
                        is_array: f.is_array,
                        is_str: f.is_str,
                        outer_depth: 0,
                    },
                );
            }
            for m in &meta.methods {
                env.insert(
                    m.name.clone(),
                    Binding::InstanceMethod {
                        name: m.name.clone(),
                        ret_float: m.ret_float,
                        outer_depth: 0,
                    },
                );
            }
        }
        self.bind_instance_types(class_sym, &mut env);
        (env, scope)
    }

    fn lower_class_decl(&mut self, cd: &CstNode, _tmpl: &CstNode) -> Result<(), String> {
        let Some(name) = cd.child_rule("Id").map(node_id_text) else {
            return Ok(());
        };
        let sym = qualified_symbol(&self.module_path, &name);
        let Some(meta) = self.class_metas.get(&sym).cloned() else {
            return Ok(());
        };
        let nested_classes: Vec<(&CstNode, &CstNode)> = template_stats(cd)
            .into_iter()
            .filter_map(|ts| {
                let tmpl = ts.child_rule("Def")?.child_rule("TmplDef")?;
                Some((tmpl.child_rule("ClassDef")?, tmpl))
            })
            .collect();
        let nested_path = self.module_path.child(&name);
        if !nested_classes.is_empty() {
            let saved = self.enter_module(nested_path.clone(), false);
            for (ncd, ntmpl) in &nested_classes {
                self.register_case_class(ncd);
                self.lower_class_decl(ncd, ntmpl)?;
            }
            self.leave_module(saved);
        }
        if !nested_classes.is_empty() {
            self.scopes.push(Scope {
                path: nested_path,
                package: false,
            });
        }
        let aux_res = (|| -> Result<(), String> {
            for (index, definition) in auxiliary_defs(&template_stats(cd)).enumerate() {
                self.lower_auxiliary_constructor(&meta, index, definition)?;
            }
            if meta.kind == ClassKind::CaseClass
                && (meta.has_body_defs || !meta.parent_refs.is_empty())
            {
                self.lower_case_class_methods(&meta, cd)?;
            }
            if meta.kind == ClassKind::CaseClass {
                self.lower_maker(&meta, cd)?;
                self.lower_throwable_case_class(&meta, cd)?;
            }
            if !meta.emits_class_runtime() {
                return Ok(());
            }
            let lin = linearized_ancestors(&sym, &self.class_metas);
            self.lower_template_impl(&meta, &lin, cd, &[])
        })();
        if !nested_classes.is_empty() {
            self.scopes.pop();
        }
        aux_res
    }

    fn lower_auxiliary_constructor(
        &mut self,
        class: &ScalaClassMeta,
        index: usize,
        definition: &CstNode,
    ) -> Result<(), String> {
        let unsupported = || unsupported_expression(definition);
        let clauses = definition
            .child_rule("DefParamClauses")
            .ok_or_else(unsupported)?;
        if clauses.child_rules("DefTermClause").len() != 1
            || clauses
                .child_rules("DefTermClause")
                .iter()
                .any(|c| is_implicit_term_clause(c))
        {
            return Err(unsupported());
        }
        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        let mut params = Vec::new();
        let outer_v = if class.kind == ClassKind::Class {
            class.outer_class.as_ref().map(|outer_sym| {
                let ov = self.fresh.fresh("_outer");
                self.populate_outer_member_env(outer_sym, true, &mut env);
                scope.insert(ov.clone());
                params.push(ov.clone());
                (outer_sym.clone(), ov)
            })
        } else {
            None
        };
        for (name, is_float, is_array) in extract_def_params(clauses) {
            let symbol = self.fresh.fresh("_aux_arg");
            env.insert(
                name,
                Binding::Val {
                    var: symbol.clone(),
                    is_float,
                    is_array,
                },
            );
            scope.insert(symbol.clone());
            params.push(symbol);
        }
        let user_start = usize::from(outer_v.is_some());
        self.note_param_types(definition, &params[user_start..]);
        let (delegate, list, rest) = auxiliary_body(definition).ok_or_else(unsupported)?;
        let (prev_cls, prev_this) = if let Some((ref outer_sym, ref ov)) = outer_v {
            (
                self.current_class.replace(outer_sym.clone()),
                self.current_this.replace(ov.clone()),
            )
        } else {
            (self.current_class.clone(), self.current_this.clone())
        };
        let args_res = self.extract_parens_exprs(list, &env, &scope);
        self.current_class = prev_cls;
        self.current_this = prev_this;
        let args = args_res?;
        let outer_arg = outer_v.as_ref().map(|(_, ov)| var(ov));
        let made = self.call_constructor(class, index, outer_arg, args, delegate, Some(list))?;
        let body = if rest.is_empty() {
            made
        } else {
            let instance = self.fresh.fresh("_instance");
            self.var_classes
                .insert(instance.clone(), class.symbol.clone());
            let old_class = self.current_class.replace(class.symbol.clone());
            let old_this = self.current_this.replace(instance.clone());
            let rest = self.lower_auxiliary_rest(class, &instance, &rest, env, scope);
            self.current_class = old_class;
            self.current_this = old_this;
            let ignored = self.fresh.fresh("_aux_body");
            let_in(&instance, made, let_in(ignored, rest?, var(&instance)))
        };
        self.funcs.push(simple_fn(
            auxiliary_symbol(&class.symbol, index),
            true,
            params,
            body,
        ));
        Ok(())
    }

    fn call_constructor(
        &mut self,
        class: &ScalaClassMeta,
        earlier: usize,
        outer_arg: Option<FrontendExpr>,
        args: Vec<TypedExpr>,
        node: &CstNode,
        list: Option<&CstNode>,
    ) -> Result<FrontendExpr, String> {
        let found = list.and_then(|list| self.overload_at(list.span.start.offset));
        let constructors =
            std::iter::once(None).chain((0..earlier.min(class.auxiliary.len())).map(Some));
        let suffix = |index: Option<usize>| {
            index.map_or_else(String::new, |i| auxiliary_symbol(&class.symbol, i))
        };
        if let Some(selected) = found_overload(
            found,
            constructors,
            |index| suffix(*index),
            &class.symbol,
            node,
        )? {
            return Ok(self.call_selected_constructor(class, selected, outer_arg, args, node));
        }
        let types: Vec<_> = args.iter().map(overload_argument_type).collect();
        let primary: Vec<_> = class
            .ctor_params
            .iter()
            .map(|p| crate::typeck::parse_type_text(&p.ty, &self.current_type_params))
            .collect();
        let matches = |expected: &[Ty]| {
            expected.len() == types.len()
                && expected
                    .iter()
                    .zip(&types)
                    .all(|(a, b)| a == b || *a == Ty::Undetermined || *b == Ty::Undetermined)
        };
        let mut choices = std::iter::once((None, primary.as_slice()))
            .chain(
                class
                    .auxiliary
                    .iter()
                    .take(earlier)
                    .enumerate()
                    .map(|(i, p)| (Some(i), p.as_slice())),
            )
            .filter(|(_, p)| matches(p));
        let Some((selected, _)) = choices.next() else {
            return Err(format!(
                "{}:{}: no overload of `{}`",
                node.span.start.line, node.span.start.column, class.symbol
            ));
        };
        if choices.next().is_some() {
            return Err(format!(
                "{}:{}: ambiguous name `{}`",
                node.span.start.line, node.span.start.column, class.symbol
            ));
        }
        Ok(self.call_selected_constructor(class, selected, outer_arg, args, node))
    }

    /// The statements `rest` of a constructor `def this` with the parameters `env`, which run on the
    /// value `instance` of `class`.
    fn lower_auxiliary_rest(
        &mut self,
        class: &ScalaClassMeta,
        instance: &str,
        rest: &[&CstNode],
        env: BTreeMap<String, Binding>,
        mut scope: BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let Some(layout) = cases::layout(class) else {
            let lin = linearized_ancestors(&class.symbol, &self.class_metas);
            let (mut members, own) =
                self.build_class_member_env(&class.symbol, instance, None, &lin);
            members.extend(env);
            scope.extend(own);
            return Ok(self.lower_block_stats(rest, &members, &scope)?.expr);
        };
        // The fields of a `case class` are those of its constructor.
        scope.insert(instance.to_owned());
        let this = Binding::Val {
            var: instance.to_owned(),
            is_float: false,
            is_array: false,
        };
        let mut members = BTreeMap::from([("this".to_owned(), this)]);
        let mut result = Ok(unit()); // default: replaced below
        let alt = self.layout_alt(&layout, |ctx, bindings| {
            for ((field, cell), binding) in layout.fields.iter().zip(bindings) {
                scope.insert(binding.clone());
                members.insert(field.name.clone(), ctx.field_binding(field, *cell, binding));
            }
            members.extend(env);
            result = ctx
                .lower_block_stats(rest, &members, &scope)
                .map(|rest| rest.expr);
            unit() // default: the body is set below
        });
        Ok(case_expr(
            var(instance),
            vec![FrontendAlt {
                body: result?,
                ..alt
            }],
            None,
        ))
    }

    /// The call of the constructor `def this` with the index `selected`, or of that of the head of
    /// the class.
    fn call_selected_constructor(
        &mut self,
        class: &ScalaClassMeta,
        selected: Option<usize>,
        outer_arg: Option<FrontendExpr>,
        args: Vec<TypedExpr>,
        node: &CstNode,
    ) -> FrontendExpr {
        let mut args: Vec<_> = args.into_iter().map(|a| a.expr).collect();
        if let Some(outer_expr) = outer_arg {
            args.insert(0, outer_expr);
        }
        match selected {
            Some(index) => app(auxiliary_symbol(&class.symbol, index), args),
            None if class.kind == ClassKind::CaseClass => {
                let tag = ctor_hash(&class.symbol);
                let fields = self.con_arity(&class.symbol, args.len());
                self.ctors.get_or_register(&class.symbol, fields);
                self.construct(&class.symbol, tag, args)
            }
            None => self.make_instance(&class.symbol, node, args),
        }
    }

    fn lower_case_class_methods(
        &mut self,
        meta: &ScalaClassMeta,
        cd: &CstNode,
    ) -> Result<(), String> {
        let tag = self
            .ctors
            .ctors
            .get(&meta.symbol)
            .map(|(t, _)| *t)
            .unwrap_or_else(|| ctor_hash(&meta.symbol));
        let fields = cases::layout(meta).map_or_else(Vec::new, |l| l.fields);
        let lin = linearized_ancestors(&meta.symbol, &self.class_metas);
        let own_methods: BTreeSet<String> = meta.methods.iter().map(|m| m.name.clone()).collect();
        let mut inherited: Vec<(String, ClassMethodMeta)> = Vec::new();
        for anc_sym in lin.iter().rev() {
            if anc_sym == &meta.symbol {
                continue;
            }
            let Some(anc_meta) = self.class_metas.get(anc_sym) else {
                continue;
            };
            for m in &anc_meta.methods {
                if !(anc_sym == "scala__Throwable" && m.name == exceptions::GET_MESSAGE)
                    && !m.is_abstract
                    && !own_methods.contains(&m.name)
                {
                    if let Some(slot) = inherited.iter_mut().find(|(_, em)| em.name == m.name) {
                        *slot = (anc_sym.clone(), m.clone());
                    } else {
                        inherited.push((anc_sym.clone(), m.clone()));
                    }
                }
            }
        }
        let as_inst_sym = format!("{}__as_inst", meta.symbol);
        let mut inh_bindings: Vec<(String, String, bool, Vec<usize>)> = Vec::new();
        if !inherited.is_empty() {
            self.emit_case_class_as_inst(meta, tag, &fields, &lin, &as_inst_sym);
            for (anc_sym, m) in &inherited {
                let inh_sym = format!("{}__inh_{}", meta.symbol, m.name);
                let c_this = self.fresh.fresh("_cthis");
                let mut params = vec![c_this.clone()];
                let mut call_args = vec![app(&as_inst_sym, vec![var(&c_this)])];
                for i in 0..m.arity {
                    let pv = self.fresh.fresh(&format!("_ia{i}"));
                    params.push(pv.clone());
                    call_args.push(var(&pv));
                }
                let body = app(format!("{anc_sym}__{}", m.name), call_args);
                self.funcs.push(simple_fn(&inh_sym, true, params, body));
                let plists = if m.param_lists.is_empty() {
                    if m.arity == 0 {
                        Vec::new()
                    } else {
                        vec![m.arity]
                    }
                } else {
                    m.param_lists.clone()
                };
                inh_bindings.push((m.name.clone(), inh_sym, m.ret_float, plists));
            }
        }
        for ts in template_stats(cd) {
            let Some(def) = ts.child_rule("Def") else {
                continue;
            };
            let Some(dd) = def.child_rule("DefDef") else {
                continue;
            };
            if has_kw(dd, "this") {
                continue;
            }
            let Some(mname) = dd.child_rule("Id").map(node_id_text) else {
                continue;
            };
            let Some(body_n) = dd.child_rule("Body") else {
                continue;
            };
            let this_v = self.fresh.fresh("_this");
            let mut env = BTreeMap::new();
            let mut scope = BTreeSet::new();
            scope.insert(this_v.clone());
            self.var_classes.insert(this_v.clone(), meta.symbol.clone());
            for name in ["this".to_owned(), this_of(&symbol_name(&meta.symbol))] {
                env.insert(
                    name,
                    Binding::Val {
                        var: this_v.clone(),
                        is_float: false,
                        is_array: false,
                    },
                );
            }
            let mut fbinds = Vec::with_capacity(fields.len());
            for (f, cell) in &fields {
                let fv = self.fresh.fresh(&format!("_{}", clean_sym(&f.name)));
                scope.insert(fv.clone());
                let binding = self.field_binding(f, *cell, &fv);
                env.insert(f.name.clone(), binding);
                fbinds.push(fv);
            }
            for (mname, inh_sym, ret_float, plists) in &inh_bindings {
                env.insert(
                    mname.clone(),
                    Binding::LocalFn {
                        sym: inh_sym.clone(),
                        caps: vec![this_v.clone()],
                        ret_float: *ret_float,
                    },
                );
                self.local_param_lists
                    .insert(inh_sym.clone(), plists.clone());
            }
            let params_info = dd
                .child_rule("DefParamClauses")
                .map(extract_def_params)
                .unwrap_or_default();
            let mut pnames = vec![this_v.clone()];
            for (pname, is_flt, is_arr) in params_info {
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                env.insert(
                    pname,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: is_flt,
                        is_array: is_arr,
                    },
                );
                scope.insert(pv.clone());
                pnames.push(pv);
            }
            self.note_by_name_params(dd, &pnames[1..]);
            let name = declared_method_name(meta, &mname, dd)?;
            let symbol = format!("{}__{name}", meta.symbol);
            let types = self.bind_types(&symbol, &type_params_of(dd), &mut env, &mut scope);
            let prev_cls = self.current_class.replace(meta.symbol.clone());
            let prev_this = self.current_this.replace(this_v.clone());
            let body_e = self.lower_def_body(body_n, &env, &scope)?;
            self.current_class = prev_cls;
            self.current_this = prev_this;
            let wrapped = if fbinds.is_empty() {
                body_e
            } else {
                case_expr(
                    var(&this_v),
                    vec![FrontendAlt {
                        tag,
                        ctor_name: meta.symbol.clone(),
                        bindings: fbinds,
                        body: body_e,
                    }],
                    None,
                )
            };
            let function = self.with_types(symbol, true, types, pnames, wrapped);
            self.funcs.push(function);
        }
        Ok(())
    }

    /// Synthesize a runtime `_Inst` view of a `case class` so inherited concrete methods on
    /// parent classes/traits can read its fields through the standard vtable protocol.
    fn emit_case_class_as_inst(
        &mut self,
        meta: &ScalaClassMeta,
        tag: u32,
        fields: &[(ClassFieldMeta, bool)],
        lin: &[String],
        fn_sym: &str,
    ) {
        let this_v = self.fresh.fresh("_cc_this");
        let mut fbinds = Vec::with_capacity(fields.len());
        let mut by_name: BTreeMap<String, (String, bool)> = BTreeMap::new();
        for (f, cell) in fields {
            let fv = self.fresh.fresh(&format!("_cf_{}", clean_sym(&f.name)));
            by_name.insert(f.name.clone(), (fv.clone(), *cell));
            fbinds.push(fv);
        }
        let field_scope: BTreeSet<String> = fbinds.iter().cloned().collect();
        let mut vt_entries: BTreeMap<u32, FrontendExpr> = BTreeMap::new();
        let metas_rc = self.class_metas.clone();
        for anc_sym in lin.iter().rev() {
            let Some(anc_meta) = metas_rc.get(anc_sym) else {
                continue;
            };
            for f in anc_meta
                .ctor_params
                .iter()
                .chain(anc_meta.body_fields.iter())
            {
                if let Some((fv, is_cell)) = by_name.get(&f.name) {
                    let t_p = self.fresh.fresh("_ft");
                    let body = if *is_cell {
                        prim(PrimOp::RefGet, vec![var(fv)])
                    } else {
                        var(fv)
                    };
                    let clo = self.lift_closure(vec![t_p], body, &field_scope);
                    vt_entries.insert(vt_key_field_get(anc_sym, &f.name), clo);
                }
            }
            for m in &anc_meta.methods {
                if !m.is_abstract {
                    let key = vt_key_method(&m.name);
                    let m_fn = format!("{anc_sym}__{}", m.name);
                    let clo = if anc_sym == &meta.symbol && !fbinds.is_empty() {
                        let mut c_params = vec![self.fresh.fresh("_vt_this")];
                        let mut call_args = vec![make_con(
                            tag,
                            &meta.symbol,
                            fbinds.iter().map(var).collect(),
                        )];
                        for i in 0..m.arity {
                            let p = self.fresh.fresh(&format!("_vp_{i}"));
                            call_args.push(var(&p));
                            c_params.push(p);
                        }
                        self.lift_closure(c_params, app(m_fn, call_args), &field_scope)
                    } else {
                        mimoid_lang_common::ir::closure(m_fn, Vec::new())
                    };
                    vt_entries.insert(key, clo);
                }
            }
        }
        let is_target = self.fresh.fresh("_is_t");
        let is_this = self.fresh.fresh("_is_self");
        let no_match = bool_lit(false); // default: false when no ancestor hash matches
        let is_body = lin.iter().fold(no_match, |acc, anc| {
            if_else(
                prim(
                    PrimOp::Eq,
                    vec![var(&is_target), int(ctor_hash(anc) as i64)],
                ),
                bool_lit(true),
                acc,
            )
        });
        vt_entries.insert(
            VT_IS,
            self.lift_closure(vec![is_this, is_target], is_body, &BTreeSet::new()),
        );
        let mid_v = self.fresh.fresh("_mid");
        let vt_body = vt_entries.into_iter().fold(
            FrontendExpr::BuiltinCall {
                name: mimoid::builtins::UNSUPPORTED_BUILTIN.to_owned(),
                args: Vec::new(),
            },
            |acc, (k, clo)| if_else(prim(PrimOp::Eq, vec![var(&mid_v), int(k as i64)]), clo, acc),
        );
        let vt_clo = self.lift_closure(vec![mid_v], vt_body, &field_scope);
        let inst = make_con(
            TAG_INST,
            "_Inst",
            vec![vt_clo, int(ctor_hash(&meta.symbol) as i64)],
        );
        let wrapped = if fbinds.is_empty() {
            inst
        } else {
            case_expr(
                var(&this_v),
                vec![FrontendAlt {
                    tag,
                    ctor_name: meta.symbol.clone(),
                    bindings: fbinds,
                    body: inst,
                }],
                None,
            )
        };
        self.funcs
            .push(simple_fn(fn_sym, true, vec![this_v], wrapped));
    }

    /// Keep the types of the variables of `env` for the fields of `class` that capture them.
    fn note_captured_types(&mut self, class: &str, env: &BTreeMap<String, Binding>) {
        for (raw, b) in env {
            let (v, prefix) = match b {
                Binding::Val { var, .. } => (var, "_cap_"),
                Binding::MutCell { cell, .. } => (cell, "_cap_mut_"),
                Binding::OuterThis { class_sym, .. } => {
                    let key = captured_ty_key(class, &format!("_cap_{raw}"));
                    self.var_tys.insert(key, Ty::Con(class_sym.clone()));
                    continue;
                }
                _ => continue,
            };
            if let Some(ty) = self
                .var_tys
                .get(v)
                .cloned()
                .and_then(|ty| self.library_ty(ty))
            {
                let key = captured_ty_key(class, &format!("{prefix}{raw}"));
                self.var_tys.insert(key, ty);
            }
        }
    }

    fn lower_enum_decl(&mut self, ed: &CstNode) -> Result<(), String> {
        let Some(enum_name) = ed.child_rule("Id").map(node_id_text) else {
            return Ok(());
        };
        let enum_sym = qualified_symbol(&self.module_path, &enum_name);
        self.reject_body_statements(ed)?;
        let tstats = template_stats(ed);
        let has_methods = tstats.iter().any(|ts| {
            ts.child_rule("Def")
                .and_then(|d| d.child_rule("DefDef"))
                .is_some_and(|dd| dd.child_rule("Body").is_some())
        });
        if !has_methods {
            return Ok(());
        }
        let outer = self.enter_module(self.module_path.child(&enum_name), false);
        for ts in tstats {
            let Some(def) = ts.child_rule("Def") else {
                continue;
            };
            let Some(dd) = def.child_rule("DefDef") else {
                continue;
            };
            let Some(mname) = dd.child_rule("Id").map(node_id_text) else {
                continue;
            };
            let Some(body_n) = dd.child_rule("Body") else {
                continue;
            };
            let this_v = self.fresh.fresh("_this");
            let mut env = BTreeMap::new();
            let mut scope = BTreeSet::new();
            scope.insert(this_v.clone());
            self.var_classes.insert(this_v.clone(), enum_sym.clone());
            for name in ["this".to_owned(), this_of(&symbol_name(&enum_sym))] {
                env.insert(
                    name,
                    Binding::Val {
                        var: this_v.clone(),
                        is_float: false,
                        is_array: false,
                    },
                );
            }
            let params_info = dd
                .child_rule("DefParamClauses")
                .map(extract_def_params)
                .unwrap_or_default();
            let mut pnames = vec![this_v.clone()];
            for (pname, is_flt, is_arr) in params_info {
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                env.insert(
                    pname,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: is_flt,
                        is_array: is_arr,
                    },
                );
                scope.insert(pv.clone());
                pnames.push(pv);
            }
            self.note_param_types(dd, &pnames[1..]);
            let symbol = format!("{enum_sym}__{mname}");
            let types = self.bind_types(&symbol, &type_params_of(dd), &mut env, &mut scope);
            let prev_cls = self.current_class.replace(enum_sym.clone());
            let prev_this = self.current_this.replace(this_v);
            let body_e = self.lower_def_body(body_n, &env, &scope)?;
            self.current_class = prev_cls;
            self.current_this = prev_this;
            let function = self.with_types(symbol, true, types, pnames, body_e);
            self.funcs.push(function);
        }
        self.leave_module(outer);
        Ok(())
    }

    fn lower_object_method_impl(
        &mut self,
        obj_sym: &str,
        static_sym: &str,
        dd: &CstNode,
    ) -> Result<(FrontendFunc, types::TypeParams), String> {
        let name = dd
            .child_rule("Id")
            .map(node_id_text)
            .ok_or("def missing Id")?;
        let name = if let Some(meta) = self.class_metas.get(&obj_meta_key(obj_sym)) {
            declared_method_name(meta, &name, dd)?
        } else {
            name
        };
        let sym = format!("{obj_sym}__{name}__impl");
        let this_v = self.fresh.fresh("_this");
        let rt_sym = obj_meta_key(obj_sym);
        let lin = linearized_ancestors(&rt_sym, &self.class_metas);
        let (mut env, mut scope) = self.build_class_member_env(&rt_sym, &this_v, None, &lin);
        self.var_classes.insert(this_v.clone(), rt_sym.clone());

        let params_info = dd
            .child_rule("DefParamClauses")
            .map(extract_def_params)
            .unwrap_or_default();
        let mut pnames = vec![this_v.clone()];
        for (pname, is_flt, is_arr) in params_info {
            let v = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            env.insert(
                pname,
                Binding::Val {
                    var: v.clone(),
                    is_float: is_flt,
                    is_array: is_arr,
                },
            );
            scope.insert(v.clone());
            pnames.push(v);
        }
        let saved_imps = self.local_implicits.len();
        let saved_tps = self.push_def_type_params(dd);
        self.note_param_types(dd, &pnames[1..]);
        for (iname, ity, i_flt, i_arr) in extract_def_implicit_params(dd) {
            let iv = self.fresh.fresh(&format!("_{}", clean_sym(&iname)));
            if let Some(hc) = ty_head_con(&ity)
                && let Some(cs) = self.resolve_class_by_parts(&[hc.to_owned()])
            {
                self.var_classes.insert(iv.clone(), cs);
            }
            self.var_tys.insert(iv.clone(), ity.clone());
            self.local_implicits.push((iv.clone(), ity));
            env.insert(
                iname,
                Binding::Val {
                    var: iv.clone(),
                    is_float: i_flt,
                    is_array: i_arr,
                },
            );
            scope.insert(iv.clone());
            pnames.push(iv);
        }
        let prev_cls = self.current_class.replace(rt_sym);
        let prev_this = self.current_this.replace(this_v);
        self.type_keys.insert(sym.clone(), static_sym.to_owned());
        let types = self.bind_types(&sym, &type_params_of(dd), &mut env, &mut scope);
        let body = if let Some(b) = dd.child_rule("Body") {
            self.lower_def_body(b, &env, &scope)?
        } else {
            self.reject_expr(dd)?.expr
        };
        self.local_implicits.truncate(saved_imps);
        self.current_type_params = saved_tps;
        self.current_class = prev_cls;
        self.current_this = prev_this;
        Ok((
            self.method_with_types(sym, types.clone(), pnames, body),
            types,
        ))
    }

    fn lower_object_instance(
        &mut self,
        meta: &ScalaClassMeta,
        obj: &CstNode,
    ) -> Result<(), String> {
        let rt_sym = obj_meta_key(&meta.symbol);
        let lin = linearized_ancestors(&rt_sym, &self.class_metas);
        self.lower_ctor_args_fn(&meta.symbol, &rt_sym, obj, &[])?;
        self.funcs.push(simple_fn(
            format!("{rt_sym}__body_init"),
            true,
            vec!["_this".to_owned()],
            unit(), // default: a module without a body to run
        ));
        let ty = Ty::Con(crate::typeck::decls::object_type(&meta.symbol));
        let inst_expr = self.build_inst_expr(&meta.symbol, &lin, Vec::new(), &ty);
        let inst_sym = format!("{}{OBJ_INST_SUFFIX}", meta.symbol);
        let init_sym = format!("{inst_sym}{VAL_INIT_SUFFIX}");
        self.funcs
            .push(simple_fn(&init_sym, false, Vec::new(), inst_expr));
        self.funcs.push(simple_fn(
            inst_sym,
            true,
            Vec::new(),
            app(init_sym, Vec::new()),
        ));
        Ok(())
    }

    fn lower_anon_new_body(
        &mut self,
        nb: &CstNode,
        outer_env: &BTreeMap<String, Binding>,
        _scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let anon_sym = generated_symbol(
            &self.module_path,
            self.input_index,
            &self.fresh.fresh("_Anon"),
        );
        let parent_apps = parent_constr_apps(nb);
        let mut resolved_parents: Vec<Option<(String, Option<FrontendExpr>)>> =
            Vec::with_capacity(parent_apps.len());
        for (_, parts) in &parent_apps {
            if let Some((psym, oe)) = self.resolve_value_new_target(parts, outer_env, nb, nb)? {
                resolved_parents.push(Some((psym, Some(oe))));
            } else {
                resolved_parents.push(self.parent_class(parts).map(|psym| (psym, None)));
            }
        }
        // An import can name the parent here, so the class is found now.
        let parent_refs: Vec<Vec<String>> = parent_apps
            .iter()
            .zip(&resolved_parents)
            .map(|((_, parts), resolved)| {
                resolved
                    .as_ref()
                    .and_then(|(class, _)| self.class_metas.get(class))
                    .map_or_else(
                        || parts.clone(),
                        |class| {
                            let mut path = class.module_path.0.clone();
                            path.push(symbol_name(&class.symbol));
                            path
                        },
                    )
            })
            .collect();
        let tstats = template_stats_from_body_container(nb);
        let (body_fields, methods, has_body_defs) = collect_template_members(&tstats);

        // Capture outer `Val` / `MutCell` / `OuterThis` locals and parent outer instances as hidden constructor parameters on the anon class.
        let mut cap_names: Vec<(String, FrontendExpr, bool, bool, bool)> = Vec::new();
        for (raw, b) in outer_env {
            match b {
                Binding::Val {
                    var: v,
                    is_float,
                    is_array,
                } => {
                    cap_names.push((raw.clone(), var(v), false, *is_float, *is_array));
                }
                Binding::MutCell {
                    cell,
                    is_float,
                    is_array,
                } => {
                    cap_names.push((raw.clone(), var(cell), true, *is_float, *is_array));
                }
                Binding::OuterThis { depth, .. } => {
                    if let Some((recv_expr, _)) = self.outer_receiver(*depth) {
                        cap_names.push((raw.clone(), recv_expr, false, false, false));
                    }
                }
                _ => {}
            }
        }
        for (idx, ((ca, _), resolved)) in parent_apps.iter().zip(resolved_parents).enumerate() {
            if let Some((psym, explicit_outer)) = resolved
                && let Some(pmeta) = self.class_metas.get(&psym).cloned()
                && pmeta.emits_class_runtime()
                && matches!(pmeta.kind, ClassKind::Class | ClassKind::Trait)
                && let Some(ref p_outer) = pmeta.outer_class
            {
                let oe = explicit_outer
                    .or_else(|| self.resolve_enclosing_instance(p_outer, outer_env))
                    .ok_or_else(|| {
                        format!(
                            "{}:{}: missing enclosing instance of `{p_outer}` for `{psym}`",
                            ca.span.start.line, ca.span.start.column
                        )
                    })?;
                cap_names.push((format!("_parent_outer_{idx}"), oe, false, false, false));
            }
        }
        let ctor_params: Vec<ClassFieldMeta> = cap_names
            .iter()
            .map(|(n, _, is_mut, is_flt, is_arr)| ClassFieldMeta {
                name: if *is_mut {
                    format!("_cap_mut_{n}")
                } else {
                    format!("_cap_{n}")
                },
                is_var: false,
                is_lazy: false,
                is_float: *is_flt,
                is_array: *is_arr,
                is_str: false,
                has_init: true,
                has_default: false,
                ty: outer_env
                    .get(n)
                    .map(|b| self.captured_type_text(b))
                    .unwrap_or_default(),
            })
            .collect();

        let anon_meta = ScalaClassMeta {
            symbol: anon_sym.clone(),
            module_path: self.module_path.clone(),
            kind: ClassKind::Class,
            parent_refs,
            ctor_params,
            auxiliary: Vec::new(),
            body_fields,
            methods,
            enum_cases: Vec::new(),
            has_body_defs,
            outer_class: None,
        };

        // Compute linearization using parent_refs + temporary meta insertion.
        let mut metas_owned = (*self.class_metas).clone();
        metas_owned.insert(anon_sym.clone(), anon_meta.clone());
        let prev_metas = std::mem::replace(&mut self.class_metas, Rc::new(metas_owned));
        let lin = linearized_ancestors(&anon_sym, &self.class_metas);

        self.note_captured_types(&anon_sym, outer_env);
        let mut extra_cap_env = Vec::new();
        for (raw, _, is_mut, is_flt, is_arr) in &cap_names {
            let field_key = if *is_mut {
                format!("_cap_mut_{raw}")
            } else {
                format!("_cap_{raw}")
            };
            let owner = if *is_mut {
                format!("_cap_mut_{anon_sym}")
            } else {
                format!("_cap_{anon_sym}")
            };
            extra_cap_env.push((
                raw.clone(),
                Binding::InstanceField {
                    owner_sym: owner,
                    name: field_key,
                    is_var: false,
                    is_float: *is_flt,
                    is_array: *is_arr,
                    is_str: false,
                    outer_depth: 0,
                },
            ));
        }

        // Lower methods, ctor_args (passing parent constr args from `nb`), body_init, and `new`.
        self.lower_anon_template_impl(&anon_meta, &lin, nb, outer_env, _scope, &extra_cap_env)?;
        let cap_exprs: Vec<FrontendExpr> = cap_names.into_iter().map(|(_, e, _, _, _)| e).collect();
        self.class_metas = prev_metas;

        Ok(TypedExpr::inst(
            app(format!("{anon_sym}__new"), cap_exprs),
            anon_sym,
        ))
    }

    fn lower_template_impl(
        &mut self,
        meta: &ScalaClassMeta,
        lin: &[String],
        node: &CstNode,
        extra_env: &[(String, Binding)],
    ) -> Result<(), String> {
        let tstats = template_stats(node);
        let self_alias = template_self_alias(node);
        self.lower_methods_for_class(meta, lin, &tstats, self_alias.as_deref(), extra_env)?;
        let ty = self.own_type(&meta.symbol);
        self.lower_ctor_args_fn(&meta.symbol, &meta.symbol, node, extra_env)?;
        self.lower_body_init_fn(meta, lin, &tstats, self_alias.as_deref(), extra_env)?;
        if meta.kind == ClassKind::Class {
            let has_outer = meta.outer_class.is_some();
            let mut pvars = Vec::with_capacity(meta.ctor_params.len() + usize::from(has_outer));
            if has_outer {
                pvars.push(self.fresh.fresh("_outer"));
            }
            for cp in &meta.ctor_params {
                pvars.push(self.fresh.fresh(&format!("_cp_{}", clean_sym(&cp.name))));
            }
            let user_pvars = &pvars[usize::from(has_outer)..];
            if let Some(cc) = node.child_rule("ClassConstr") {
                let mut prev_params: Vec<(String, String, bool, bool)> = Vec::new();
                for (i, cp_node) in cc.find_all("ClsParam").into_iter().enumerate() {
                    if let Some(p) = cp_node.child_rule("Param")
                        && let Some(def_expr) = p.child_rule("Expr")
                        && let Some(cp_meta) = meta.ctor_params.get(i)
                    {
                        let (mut denv, mut dscope) = (BTreeMap::new(), BTreeSet::new());
                        let mut dpvars = Vec::new();
                        let (prev_cls, prev_this) = if let Some(ref outer_sym) = meta.outer_class {
                            let ov = self.fresh.fresh("_outer");
                            self.populate_outer_member_env(outer_sym, true, &mut denv);
                            dscope.insert(ov.clone());
                            dpvars.push(ov.clone());
                            (
                                self.current_class.replace(outer_sym.clone()),
                                self.current_this.replace(ov),
                            )
                        } else {
                            (self.current_class.clone(), self.current_this.clone())
                        };
                        for &(ref name, ref v, is_float, is_array) in &prev_params {
                            dscope.insert(v.clone());
                            dpvars.push(v.clone());
                            denv.insert(
                                name.clone(),
                                Binding::Val {
                                    var: v.clone(),
                                    is_float,
                                    is_array,
                                },
                            );
                        }
                        let dbody_res = self.lower_expr(def_expr, &denv, &dscope);
                        self.current_class = prev_cls;
                        self.current_this = prev_this;
                        let dbody = dbody_res?.expr;
                        let dsym = format!("{}__default_{}", meta.symbol, i + 1);
                        self.funcs.push(simple_fn(dsym, true, dpvars, dbody));
                        let pv = user_pvars[i].clone();
                        prev_params.push((
                            cp_meta.name.clone(),
                            pv,
                            cp_meta.is_float,
                            cp_meta.is_array,
                        ));
                    } else if let Some(cp_meta) = meta.ctor_params.get(i) {
                        let pv = user_pvars[i].clone();
                        prev_params.push((
                            cp_meta.name.clone(),
                            pv,
                            cp_meta.is_float,
                            cp_meta.is_array,
                        ));
                    }
                }
            }
            let symbol = format!("{}__new", meta.symbol);
            let (mut env, mut scope) = (BTreeMap::new(), BTreeSet::new());
            let types = self.bind_types(&symbol, &[], &mut env, &mut scope);
            let outer_types = self.use_types(&env);
            let args = pvars.iter().map(var).collect();
            let body = self.build_inst_expr(&meta.symbol, lin, args, &ty);
            self.types = outer_types;
            let function = self.with_types(symbol, true, types, pvars, body);
            self.funcs.push(function);
        }
        Ok(())
    }

    fn lower_anon_template_impl(
        &mut self,
        meta: &ScalaClassMeta,
        lin: &[String],
        nb: &CstNode,
        outer_env: &BTreeMap<String, Binding>,
        outer_scope: &BTreeSet<String>,
        extra_env: &[(String, Binding)],
    ) -> Result<(), String> {
        let tstats = template_stats_from_body_container(nb);
        let self_alias = nb.child_rule("TemplateBody").and_then(|tb| {
            tb.child_rules("TemplateStats").into_iter().find_map(|ts| {
                ts.child_rule("SelfType")
                    .filter(|st| !has_kw(st, "this"))
                    .and_then(|st| st.child_rule("Id").map(node_id_text))
            })
        });
        self.lower_methods_for_class(meta, lin, &tstats, self_alias.as_deref(), extra_env)?;
        self.lower_anon_ctor_args_fn(meta, nb, outer_env, outer_scope)?;
        self.lower_body_init_fn(meta, lin, &tstats, self_alias.as_deref(), extra_env)?;

        let mut pvars = Vec::with_capacity(meta.ctor_params.len());
        for cp in &meta.ctor_params {
            pvars.push(self.fresh.fresh(&format!("_capv_{}", clean_sym(&cp.name))));
        }
        // The types of the function around the class are captured like its variables.
        let mut env = BTreeMap::new();
        for (cp, v) in meta.ctor_params.iter().zip(&pvars) {
            if let Some(name) = cp.name.strip_prefix("_cap_") {
                let binding = Binding::Val {
                    var: v.clone(),
                    is_float: false,
                    is_array: false,
                };
                env.insert(name.to_owned(), binding);
            }
        }
        let outer_types = self.use_types(&env);
        let ty = self.instance_type(nb).unwrap_or(Ty::Undetermined);
        let args = pvars.iter().map(var).collect();
        let body = self.build_inst_expr(&meta.symbol, lin, args, &ty);
        self.types = outer_types;
        self.funcs.push(simple_fn(
            format!("{}__new", meta.symbol),
            false,
            pvars,
            body,
        ));
        Ok(())
    }

    fn lower_methods_for_class(
        &mut self,
        meta: &ScalaClassMeta,
        lin: &[String],
        tstats: &[&CstNode],
        self_alias: Option<&str>,
        extra_env: &[(String, Binding)],
    ) -> Result<(), String> {
        for ts in tstats {
            let Some(def) = ts.child_rule("Def") else {
                continue;
            };
            let Some(dd) = def.child_rule("DefDef") else {
                continue;
            };
            if has_kw(dd, "this") {
                continue;
            }
            let Some(mname) = dd.child_rule("Id").map(node_id_text) else {
                continue;
            };
            let Some(body_n) = dd.child_rule("Body") else {
                continue;
            };
            let this_v = self.fresh.fresh("_this");
            let (mut env, mut scope) =
                self.build_class_member_env(&meta.symbol, &this_v, self_alias, lin);
            for (k, b) in extra_env {
                // A member hides a captured name.
                env.entry(k.clone()).or_insert_with(|| b.clone());
            }
            self.var_classes.insert(this_v.clone(), meta.symbol.clone());

            let params_info = dd
                .child_rule("DefParamClauses")
                .map(extract_def_params)
                .unwrap_or_default();
            let param_classes = dd
                .child_rule("DefParamClauses")
                .map(|p| self.extract_def_param_classes(p))
                .unwrap_or_default();
            let mut pnames = vec![this_v.clone()];
            for (idx, (pname, is_flt, is_arr)) in params_info.into_iter().enumerate() {
                let v = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                if let Some(Some(csym)) = param_classes.get(idx) {
                    self.var_classes.insert(v.clone(), csym.clone());
                }
                env.insert(
                    pname,
                    Binding::Val {
                        var: v.clone(),
                        is_float: is_flt,
                        is_array: is_arr,
                    },
                );
                scope.insert(v.clone());
                pnames.push(v);
            }
            let saved_imps = self.local_implicits.len();
            let saved_tps = self.push_def_type_params(dd);
            self.note_param_types(dd, &pnames[1..]);
            for (iname, ity, i_flt, i_arr) in extract_def_implicit_params(dd) {
                let iv = self.fresh.fresh(&format!("_{}", clean_sym(&iname)));
                if let Some(hc) = ty_head_con(&ity)
                    && let Some(cs) = self.resolve_class_by_parts(&[hc.to_owned()])
                {
                    self.var_classes.insert(iv.clone(), cs);
                }
                self.var_tys.insert(iv.clone(), ity.clone());
                self.local_implicits.push((iv.clone(), ity));
                env.insert(
                    iname,
                    Binding::Val {
                        var: iv.clone(),
                        is_float: i_flt,
                        is_array: i_arr,
                    },
                );
                scope.insert(iv.clone());
                pnames.push(iv);
            }
            let prev_cls = self.current_class.replace(meta.symbol.clone());
            let prev_this = self.current_this.replace(this_v);
            let name = declared_method_name(meta, &mname, dd)?;
            let symbol = format!("{}__{name}", meta.symbol);
            if !self.env.inference.classes.contains_key(&meta.symbol) {
                let key = format!("{}@{}", self.input_index, dd.span.start.offset);
                self.type_keys.insert(symbol.clone(), key);
            }
            let types = self.bind_types(&symbol, &type_params_of(dd), &mut env, &mut scope);
            let body_e = self.lower_def_body(body_n, &env, &scope)?;
            self.local_implicits.truncate(saved_imps);
            self.current_type_params = saved_tps;
            self.current_class = prev_cls;
            self.current_this = prev_this;
            let function = self.method_with_types(symbol, types, pnames, body_e);
            self.funcs.push(function);
        }
        Ok(())
    }

    fn lower_ctor_args_fn(
        &mut self,
        sym: &str,
        rt_sym: &str,
        node: &CstNode,
        _extra_env: &[(String, Binding)],
    ) -> Result<(), String> {
        let meta = self.class_metas.get(sym).cloned();
        let outer_class = meta
            .as_ref()
            .filter(|m| matches!(m.kind, ClassKind::Class | ClassKind::Trait))
            .and_then(|m| m.outer_class.clone());
        let ctor_params = meta.map(|m| m.ctor_params).unwrap_or_default();
        let this_v = self.fresh.fresh("_this");
        let mut pnames = vec![this_v.clone()];
        let mut env = BTreeMap::new();
        self.populate_outer_member_env(sym, false, &mut env);
        self.bind_instance_types(sym, &mut env);
        let mut scope = BTreeSet::new();
        scope.insert(this_v.clone());
        let mut stmts = Vec::new();
        let outer_v = outer_class.as_ref().map(|_| {
            let ov = self.fresh.fresh("_outer");
            pnames.push(ov.clone());
            scope.insert(ov.clone());
            stmts.push(vt_call(
                var(&this_v),
                vt_key_field_set(sym, OUTER_FIELD),
                vec![var(&ov)],
                Vec::new(),
                &mut self.fresh,
            ));
            ov
        });
        for cp in &ctor_params {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&cp.name)));
            pnames.push(pv.clone());
            scope.insert(pv.clone());
            if cp.is_by_name() {
                self.by_name_vars.insert(pv.clone());
            }
            env.insert(
                cp.name.clone(),
                Binding::Val {
                    var: pv.clone(),
                    is_float: cp.is_float,
                    is_array: cp.is_array,
                },
            );
            stmts.push(vt_call(
                var(&this_v),
                vt_key_field_set(sym, &cp.name),
                vec![var(&pv)],
                Vec::new(),
                &mut self.fresh,
            ));
        }

        let prev_cls = self.current_class.replace(sym.to_owned());
        let prev_this = self.current_this.replace(this_v.clone());
        let outer_types = self.use_types(&env);
        for (ca, parts) in parent_constr_apps(node) {
            if let Some(psym) = self.parent_class(&parts)
                && let Some(pmeta) = self.class_metas.get(&psym).cloned()
                && pmeta.emits_class_runtime()
            {
                let func = format!("{psym}__ctor_args");
                let mut first = vec![var(&this_v)];
                if matches!(pmeta.kind, ClassKind::Class | ClassKind::Trait)
                    && let Some(ref p_outer) = pmeta.outer_class
                {
                    let Some(outer_expr) =
                        outer_class
                            .as_ref()
                            .zip(outer_v.as_ref())
                            .and_then(|(oc, ov)| {
                                self.find_enclosing_instance_from(oc.clone(), var(ov), p_outer)
                            })
                    else {
                        self.types = outer_types;
                        self.current_class = prev_cls;
                        self.current_this = prev_this;
                        return Err(format!(
                            "{}:{}: missing enclosing instance of `{}` for `{}`",
                            ca.span.start.line, ca.span.start.column, p_outer, pmeta.symbol
                        ));
                    };
                    first.push(outer_expr);
                }
                let call = self.parent_ctor_call(ca, &pmeta, func, first, &env, &scope)?;
                stmts.push(call);
            }
        }
        self.types = outer_types;
        self.current_class = prev_cls;
        self.current_this = prev_this;

        let body = stmts.into_iter().rev().fold(
            unit(), /* default: the end of the statements */
            |acc, s| {
                let tmp = self.fresh.fresh("_ca");
                let_in(tmp, s, acc)
            },
        );
        self.funcs.push(simple_fn(
            format!("{rt_sym}__ctor_args"),
            true,
            pnames,
            body,
        ));
        Ok(())
    }

    /// The call of `func` with `first` and the arguments of `extends C(…)`.
    fn parent_ctor_call(
        &mut self,
        ca: &CstNode,
        parent: &ScalaClassMeta,
        func: String,
        first: Vec<FrontendExpr>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let lists = ca.child_rules("ParArgumentExprs");
        let mut args = Vec::new();
        for list in &lists {
            args.extend(self.extract_parens_exprs(list, env, scope)?);
        }
        let expected = parent.ctor_params.len();
        let exception = self.is_library_exception(&parent.symbol);
        if args.is_empty() && exception {
            args.push(default_message(&parent.symbol));
        }
        let found = (lists.first()).and_then(|list| self.overload_at(list.span.start.offset));
        if found.is_some_and(|found| found != Overload::Chosen(String::new())) {
            // Only the constructor of the head of the class fills an instance of a class below it.
            return Err(unsupported_expression(ca));
        }
        if args.len() != expected || exception && args[0].class_sym.is_some() {
            // A default or `using` argument, which the lowering does not add, or the cause.
            return Ok(self.reject_expr(ca)?.expr);
        }
        let mut call_args = first;
        call_args.extend(args.into_iter().map(|a| a.expr));
        Ok(app(func, call_args))
    }

    fn lower_anon_ctor_args_fn(
        &mut self,
        meta: &ScalaClassMeta,
        nb: &CstNode,
        _outer_env: &BTreeMap<String, Binding>,
        _outer_scope: &BTreeSet<String>,
    ) -> Result<(), String> {
        let this_v = self.fresh.fresh("_this");
        let mut pnames = vec![this_v.clone()];
        let mut cap_vars: BTreeMap<String, String> = BTreeMap::new();
        let mut stmts = Vec::new();
        for cp in &meta.ctor_params {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&cp.name)));
            pnames.push(pv.clone());
            cap_vars.insert(cp.name.clone(), pv.clone());
            stmts.push(vt_call(
                var(&this_v),
                vt_key_field_set(&meta.symbol, &cp.name),
                vec![var(&pv)],
                Vec::new(),
                &mut self.fresh,
            ));
        }
        // Pass any parent constructor arguments `(new Base(arg) { ... })` directly in the caller or here
        // For parent constr apps with literal/no-arg parents (common case): evaluate inside ctor_args.
        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        scope.insert(this_v.clone());
        for cp in &meta.ctor_params {
            if let Some(raw) = cp
                .name
                .strip_prefix("_cap_mut_")
                .or_else(|| cp.name.strip_prefix("_cap_"))
            {
                let owner = if cp.name.starts_with("_cap_mut_") {
                    format!("_cap_mut_{}", meta.symbol)
                } else {
                    format!("_cap_{}", meta.symbol)
                };
                env.insert(
                    raw.to_owned(),
                    Binding::InstanceField {
                        owner_sym: owner,
                        name: cp.name.clone(),
                        is_var: false,
                        is_float: cp.is_float,
                        is_array: cp.is_array,
                        is_str: false,
                        outer_depth: 0,
                    },
                );
            }
        }
        let prev_cls = self.current_class.replace(meta.symbol.clone());
        let prev_this = self.current_this.replace(this_v.clone());
        let outer_types = self.use_types(&env);
        for (idx, (ca, parts)) in parent_constr_apps(nb).into_iter().enumerate() {
            let psym = self.parent_class(&parts).or_else(|| {
                meta.parent_refs
                    .get(idx)
                    .and_then(|pr| self.parent_class(pr))
            });
            if let Some(psym) = psym
                && let Some(pmeta) = self.class_metas.get(&psym).cloned()
                && pmeta.emits_class_runtime()
            {
                let func = format!("{psym}__ctor_args");
                let mut first = vec![var(&this_v)];
                if matches!(pmeta.kind, ClassKind::Class | ClassKind::Trait)
                    && pmeta.outer_class.is_some()
                    && let Some(ov) = cap_vars.get(&format!("_cap__parent_outer_{idx}"))
                {
                    first.push(var(ov));
                }
                let call = self.parent_ctor_call(ca, &pmeta, func, first, &env, &scope)?;
                stmts.push(call);
            }
        }
        self.types = outer_types;
        self.current_class = prev_cls;
        self.current_this = prev_this;

        let body = stmts.into_iter().rev().fold(
            unit(), /* default: the end of the statements */
            |acc, s| {
                let tmp = self.fresh.fresh("_aca");
                let_in(tmp, s, acc)
            },
        );
        self.funcs.push(simple_fn(
            format!("{}__ctor_args", meta.symbol),
            false,
            pnames,
            body,
        ));
        Ok(())
    }

    fn lower_body_init_fn(
        &mut self,
        meta: &ScalaClassMeta,
        lin: &[String],
        tstats: &[&CstNode],
        self_alias: Option<&str>,
        extra_env: &[(String, Binding)],
    ) -> Result<(), String> {
        let this_v = self.fresh.fresh("_this");
        let (mut env, scope) = self.build_class_member_env(&meta.symbol, &this_v, self_alias, lin);
        for (k, b) in extra_env {
            // A member hides a captured name.
            env.entry(k.clone()).or_insert_with(|| b.clone());
        }
        self.var_classes.insert(this_v.clone(), meta.symbol.clone());
        let prev_cls = self.current_class.replace(meta.symbol.clone());
        let prev_this = self.current_this.replace(this_v.clone());
        let returns = self.returns.take();
        let outer_types = self.use_types(&env);

        let mut stmts = Vec::new();
        for ts in tstats {
            let Some(def) = ts.child_rule("Def") else {
                if let Some(e) = ts.child_rule("Expr") {
                    stmts.push(self.reject_expr(e)?.expr);
                }
                continue;
            };
            let Some(pd) = def.child_rule("PatDef") else {
                continue;
            };
            let is_lazy = stat_has_keyword(ts, "lazy");
            if pd.child_rule("Body").is_none() {
                continue; // An abstract field.
            }
            if pd.child_rule("Ids").is_none() {
                stmts.push(self.reject_expr(pd)?.expr);
                continue;
            }
            if is_lazy {
                for fname in patdef_bound_names(pd) {
                    let body_e = self.lower_initializer(pd, &env, &scope)?.expr;
                    self.funcs.push(simple_fn(
                        format!("{}__{VAL_INIT_SUFFIX}_{fname}", meta.symbol),
                        false,
                        vec![this_v.clone()],
                        body_e,
                    ));
                }
                continue;
            }
            let rhs = self.lower_initializer(pd, &env, &scope)?;
            if let Some(ids_n) = pd.child_rule("Ids") {
                let ids: Vec<String> = ids_n
                    .child_rules("Id")
                    .into_iter()
                    .map(node_id_text)
                    .collect();
                if ids.len() == 1 {
                    stmts.push(vt_call(
                        var(&this_v),
                        vt_key_field_set(&meta.symbol, &ids[0]),
                        vec![rhs.expr],
                        Vec::new(),
                        &mut self.fresh,
                    ));
                } else {
                    let rv = self.fresh.fresh("_fbi");
                    let mut set_seq = unit(); // default: the end of the statements
                    for raw in ids.into_iter().rev() {
                        let tmp = self.fresh.fresh("_fbs");
                        set_seq = let_in(
                            tmp,
                            vt_call(
                                var(&this_v),
                                vt_key_field_set(&meta.symbol, &raw),
                                vec![var(&rv)],
                                Vec::new(),
                                &mut self.fresh,
                            ),
                            set_seq,
                        );
                    }
                    stmts.push(let_in(rv, rhs.expr, set_seq));
                }
            }
        }
        self.current_class = prev_cls;
        self.current_this = prev_this;
        self.returns = returns;
        self.types = outer_types;

        let body = stmts.into_iter().rev().fold(
            unit(), /* default: the end of the statements */
            |acc, s| {
                let tmp = self.fresh.fresh("_bi");
                let_in(tmp, s, acc)
            },
        );
        self.funcs.push(simple_fn(
            format!("{}__body_init", meta.symbol),
            true,
            vec![this_v],
            body,
        ));
        Ok(())
    }

    fn build_inst_expr(
        &mut self,
        sym: &str,
        lin: &[String],
        ctor_args: Vec<FrontendExpr>,
        ty: &Ty,
    ) -> FrontendExpr {
        // 1. Allocate `RefNew` cells for every field across `lin`.
        let mut cells: Vec<(String, String, bool, bool)> = Vec::new(); // (owner, fname, is_lazy, is_var)
        for anc_sym in lin.iter().rev() {
            let Some(meta) = self.class_metas.get(anc_sym) else {
                continue;
            };
            if meta.outer_class.is_some()
                && matches!(meta.kind, ClassKind::Class | ClassKind::Trait)
            {
                cells.push((anc_sym.clone(), OUTER_FIELD.to_owned(), false, false));
            }
            for f in meta.ctor_params.iter().chain(meta.body_fields.iter()) {
                cells.push((anc_sym.clone(), f.name.clone(), f.is_lazy, f.is_var));
            }
        }
        let mut cell_scope = BTreeSet::new();
        let mut cell_vars = BTreeMap::new();
        for (owner, fname, _, _) in &cells {
            let cv = field_cell_name(owner, fname);
            cell_scope.insert(cv.clone());
            cell_vars.insert((owner.clone(), fname.clone()), cv);
        }

        let kept = self.kept_types(ty, lin);
        cell_scope.extend(kept.iter().map(|(_, v, _)| v.clone()));

        // 2. Build vtable closure dispatching on integer `method_key` (base to derived so overrides win).
        let mid_v = self.fresh.fresh("_mid");
        let mut vt_entries: BTreeMap<u32, FrontendExpr> = BTreeMap::new();
        let metas_rc = self.class_metas.clone();
        for (key, v, _) in &kept {
            let this = self.fresh.fresh("_t");
            let read = self.lift_closure(vec![this], var(v), &cell_scope);
            vt_entries.insert(*key, read);
        }

        for anc_sym in lin.iter().rev() {
            let Some(meta) = metas_rc.get(anc_sym) else {
                continue;
            };
            if meta.outer_class.is_some()
                && matches!(meta.kind, ClassKind::Class | ClassKind::Trait)
            {
                let cv = cell_vars[&(anc_sym.clone(), OUTER_FIELD.to_owned())].clone();
                let t_p = self.fresh.fresh("_ot");
                let getter_clo =
                    self.lift_closure(vec![t_p], prim(PrimOp::RefGet, vec![var(&cv)]), &cell_scope);
                vt_entries.insert(vt_key_field_get(anc_sym, OUTER_FIELD), getter_clo);

                let t_s = self.fresh.fresh("_ost");
                let v_s = self.fresh.fresh("_osv");
                let setter_clo = self.lift_closure(
                    vec![t_s, v_s.clone()],
                    prim(PrimOp::RefSet, vec![var(&cv), var(&v_s)]),
                    &cell_scope,
                );
                vt_entries.insert(vt_key_field_set(anc_sym, OUTER_FIELD), setter_clo);
            }
            // Constructor params & body fields for this ancestor
            for f in meta.ctor_params.iter().chain(meta.body_fields.iter()) {
                let cv = cell_vars[&(anc_sym.clone(), f.name.clone())].clone();
                let get_key = vt_key_field_get(anc_sym, &f.name);
                let set_key = vt_key_field_set(anc_sym, &f.name);
                let t_p = self.fresh.fresh("_ft");
                let getter_clo = if f.is_lazy {
                    let lv = self.fresh.fresh("_flz");
                    let lazy_body = case_expr(
                        prim(PrimOp::RefGet, vec![var(&cv)]),
                        vec![
                            FrontendAlt {
                                tag: TAG_SOME,
                                ctor_name: "Some".to_owned(),
                                bindings: vec![lv.clone()],
                                body: var(&lv),
                            },
                            FrontendAlt {
                                tag: TAG_NONE,
                                ctor_name: "None".to_owned(),
                                bindings: Vec::new(),
                                body: let_in(
                                    &lv,
                                    app(
                                        format!("{anc_sym}__{VAL_INIT_SUFFIX}_{}", f.name),
                                        vec![var(&t_p)],
                                    ),
                                    let_in(
                                        "_ls",
                                        prim(
                                            PrimOp::RefSet,
                                            vec![
                                                var(&cv),
                                                make_con(TAG_SOME, "Some", vec![var(&lv)]),
                                            ],
                                        ),
                                        var(&lv),
                                    ),
                                ),
                            },
                        ],
                        None,
                    );
                    self.lift_closure(vec![t_p], lazy_body, &cell_scope)
                } else {
                    let value = prim(PrimOp::RefGet, vec![var(&cv)]);
                    let value = if f.is_by_name() {
                        call_closure(value, vec![unit()]) // default: a by-name argument takes no value
                    } else {
                        value
                    };
                    self.lift_closure(vec![t_p], value, &cell_scope)
                };
                vt_entries.insert(get_key, getter_clo.clone());
                if f.has_init || !vt_entries.contains_key(&vt_key_method(&f.name)) {
                    vt_entries.insert(vt_key_method(&f.name), getter_clo);
                }

                let t_s = self.fresh.fresh("_st");
                let v_s = self.fresh.fresh("_sv");
                let setter_clo = self.lift_closure(
                    vec![t_s, v_s.clone()],
                    prim(PrimOp::RefSet, vec![var(&cv), var(&v_s)]),
                    &cell_scope,
                );
                vt_entries.insert(set_key, setter_clo.clone());
                if f.is_var {
                    vt_entries.insert(vt_key_setter(&f.name), setter_clo);
                }
            }
            if meta.kind == ClassKind::Object {
                for f in &meta.body_fields {
                    let tp = self.fresh.fresh("_ot");
                    let fn_sym = format!("{}__{}", meta.symbol, symbol_part(&f.name));
                    let clo = self.lift_closure(vec![tp], app(&fn_sym, Vec::new()), &cell_scope);
                    vt_entries.insert(vt_key_method(&f.name), clo);
                }
            }
            for m in &meta.methods {
                if !m.is_abstract {
                    let name = overloaded_name(meta, m);
                    let fn_sym = if meta.kind == ClassKind::Object {
                        format!("{}__{name}__impl", meta.symbol)
                    } else {
                        format!("{anc_sym}__{name}")
                    };
                    vt_entries.extend(self.typed_method(lin, m, &fn_sym));
                    vt_entries.insert(
                        vt_key_method(&name),
                        mimoid_lang_common::ir::closure(fn_sym, Vec::new()),
                    );
                }
            }
        }

        // Super entries: for each class `anc` at index `idx` in `lin`, find the first class AFTER `idx`
        // in `lin` that defines a concrete method `m`.
        for (idx, anc_sym) in lin.iter().enumerate() {
            let Some(meta) = self.class_metas.get(anc_sym) else {
                continue;
            };
            for m in &meta.methods {
                if let Some(super_owner) = lin[idx + 1..].iter().find(|next_sym| {
                    self.class_metas.get(*next_sym).is_some_and(|nm| {
                        nm.methods
                            .iter()
                            .any(|pm| pm.name == m.name && !pm.is_abstract)
                    })
                }) {
                    let fn_sym = format!("{super_owner}__{}", m.name);
                    vt_entries.insert(
                        vt_key_super(anc_sym, &m.name),
                        mimoid_lang_common::ir::closure(fn_sym, Vec::new()),
                    );
                }
            }
        }

        let ctor_sym = lin.first().map_or(sym, String::as_str);
        vt_entries.insert(VT_IS, self.is_method(lin));
        vt_entries.insert(VT_CLASS, self.class_method(ctor_sym));
        let text = self.uncaught_method(sym, lin);
        for (key, method) in self.common_methods(sym, text.as_ref()) {
            vt_entries.entry(key).or_insert(method);
        }
        if let Some(text) = text {
            vt_entries.insert(VT_UNCAUGHT, text);
        }

        let no_member = self.stop_without_member(sym);
        let vt_body = vt_entries.into_iter().fold(no_member, |acc, (key, clo)| {
            if_else(
                prim(PrimOp::Eq, vec![var(&mid_v), int(key as i64)]),
                clo,
                acc,
            )
        });
        let vt_clo = self.lift_closure(vec![mid_v], vt_body, &cell_scope);

        let inst_v = self.fresh.fresh("_new_inst");
        let mut call_args = vec![var(&inst_v)];
        call_args.extend(ctor_args);

        let mut init_seq = var(&inst_v);
        for anc_sym in lin {
            if self
                .class_metas
                .get(anc_sym)
                .is_some_and(ScalaClassMeta::emits_class_runtime)
            {
                let tmp = self.fresh.fresh("_bi_res");
                init_seq = let_in(
                    tmp,
                    app(format!("{anc_sym}__body_init"), vec![var(&inst_v)]),
                    init_seq,
                );
            }
        }
        let tmp_ca = self.fresh.fresh("_ca_res");
        let with_ctor = let_in(
            tmp_ca,
            app(format!("{ctor_sym}__ctor_args"), call_args),
            init_seq,
        );
        let with_inst = let_in(
            &inst_v,
            make_con(TAG_INST, "_Inst", vec![vt_clo, int(ctor_hash(sym) as i64)]),
            with_ctor,
        );
        cells.into_iter().rev().fold(
            Self::with_kept(kept, with_inst),
            |acc, (owner, fname, is_lazy, _)| {
                let cv = cell_vars[&(owner, fname)].clone();
                let init_val = if is_lazy {
                    make_con(TAG_NONE, "None", Vec::new())
                } else {
                    unit() // default: the constructor stores the first value
                };
                let_in(cv, prim(PrimOp::RefNew, vec![init_val]), acc)
            },
        )
    }

    fn module_def_symbol(&self, name: &str, definition: &CstNode) -> String {
        let base = qualified_symbol(&self.module_path, name);
        let variant = module_overload_symbol(&base, &overload_suffix(definition));
        if self.def_sigs.contains_key(&variant) {
            variant
        } else {
            base
        }
    }

    fn lower_top_def(
        &mut self,
        dd: &CstNode,
        outer_env: &BTreeMap<String, Binding>,
        outer_scope: &BTreeSet<String>,
    ) -> Result<FrontendFunc, String> {
        let name = dd
            .child_rule("Id")
            .map(node_id_text)
            .ok_or("def missing Id")?;
        let sym = self.module_def_symbol(&name, dd);
        let params_info = dd
            .child_rule("DefParamClauses")
            .map(extract_def_params)
            .unwrap_or_default();
        let ret_float = dd
            .child_rule("Type")
            .is_some_and(|t| is_float_type_text(&t.collect_text()));
        self.fn_ret_float.insert(sym.clone(), ret_float);

        let mut env = outer_env.clone();
        let mut scope = outer_scope.clone();
        let mut pnames = Vec::with_capacity(params_info.len());
        let param_class_names = dd
            .child_rule("DefParamClauses")
            .map(|p| self.extract_def_param_classes(p))
            .unwrap_or_default();
        let explicit_param_tys = self
            .def_sigs
            .get(&sym)
            .map(|s| s.explicit_params.clone())
            .unwrap_or_default();
        for (idx, (pname, is_flt, is_arr)) in params_info.into_iter().enumerate() {
            let v = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            if let Some(Some(csym)) = param_class_names.get(idx) {
                self.var_classes.insert(v.clone(), csym.clone());
            }
            if let Some(pty) = explicit_param_tys.get(idx) {
                self.var_tys.insert(v.clone(), pty.clone());
            }
            env.insert(
                pname,
                Binding::Val {
                    var: v.clone(),
                    is_float: is_flt,
                    is_array: is_arr,
                },
            );
            scope.insert(v.clone());
            pnames.push(v);
        }
        self.note_by_name_params(dd, &pnames);
        let saved_imps = self.local_implicits.len();
        let saved_tps = self.push_def_type_params(dd);
        for (iname, ity, i_flt, i_arr) in extract_def_implicit_params(dd) {
            let iv = self.fresh.fresh(&format!("_{}", clean_sym(&iname)));
            if let Some(hc) = ty_head_con(&ity)
                && let Some(cs) = self.resolve_class_by_parts(&[hc.to_owned()])
            {
                self.var_classes.insert(iv.clone(), cs);
            }
            self.var_tys.insert(iv.clone(), ity.clone());
            self.local_implicits.push((iv.clone(), ity));
            env.insert(
                iname,
                Binding::Val {
                    var: iv.clone(),
                    is_float: i_flt,
                    is_array: i_arr,
                },
            );
            scope.insert(iv.clone());
            pnames.push(iv);
        }
        if let Some(t) = dd.child_rule("Type")
            && let Some(csym) = self.resolve_type_class_sym(t)
        {
            self.fn_ret_class.insert(sym.clone(), csym);
        }
        let types = self.bind_types(&sym, &type_params_of(dd), &mut env, &mut scope);
        let body = if let Some(b) = dd.child_rule("Body") {
            self.lower_def_body(b, &env, &scope)?
        } else {
            self.reject_expr(dd)?.expr
        };
        self.local_implicits.truncate(saved_imps);
        self.current_type_params = saved_tps;
        Ok(self.with_types(sym, true, types, pnames, body))
    }

    fn lower_body(
        &mut self,
        body: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let value = self.lower_body_value(body, env, scope)?;
        Ok(self.changed_at(body, value))
    }

    fn lower_body_value(
        &mut self,
        body: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ib) = body.child_rule("IndentBlock")
            && let Some(blk) = ib.child_rule("Block")
        {
            return self.lower_block(blk, env, scope);
        }
        if let Some(cc) = body.child_rule("CaseClauses") {
            return self.lower_case_clauses_fn(cc, env, scope);
        }
        if let Some(e) = body.child_rule("Expr") {
            return self.lower_expr(e, env, scope);
        }
        if let Some(ec) = body.child_rule("ExprCaseClause") {
            let sv = self.fresh.fresh("_arg");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let match_e = self.inside(Place::Closure, |ctx| {
                ctx.lower_clauses(&sv, &[ec], Clauses::Values(false), env, &s2)
            })?;
            return Ok(TypedExpr::func(
                self.lift_closure(vec![sv], match_e, scope),
                Ty::Undetermined,
            ));
        }
        self.reject_expr(body)
    }

    fn lower_block(
        &mut self,
        blk: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut stats = Vec::new();
        collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut stats);
        self.lower_block_stats(&stats, env, scope)
    }

    fn lower_block_stats(
        &mut self,
        stats: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if stats.is_empty() {
            return Ok(TypedExpr::scalar(unit())); // default: a block that ends without a value
        }
        let stat = stats[0];
        let rest = &stats[1..];

        if let Some(imp) = stat.child_rule("Import") {
            let outer_imports = self.imports.len();
            self.push_import(imp)?;
            let tail = self.lower_block_stats(rest, env, scope);
            self.imports.truncate(outer_imports);
            return tail;
        }

        if let Some(def) = stat.child_rule("Def") {
            if let Some(pd) = def.child_rule("PatDef") {
                return self.lower_block_patdef(stat, def, pd, rest, env, scope);
            } else if let Some(dd) = def.child_rule("DefDef") {
                let raw_name = dd
                    .child_rule("Id")
                    .map(node_id_text)
                    .ok_or("local def missing Id")?;
                let lifted_sym = self.fresh.fresh(&clean_sym(&raw_name));
                if let Some(p) = dd.child_rule("DefParamClauses") {
                    self.local_param_lists
                        .insert(lifted_sym.clone(), clause_sizes(p));
                }
                let params_info = dd
                    .child_rule("DefParamClauses")
                    .map(extract_def_params)
                    .unwrap_or_default();
                let ret_float = dd
                    .child_rule("Type")
                    .is_some_and(|t| is_float_type_text(&t.collect_text()));

                let mut inner_env = env.clone();
                let mut inner_scope = scope.clone();
                let mut raw_param_vars = Vec::with_capacity(params_info.len());
                for (pname, is_flt, is_arr) in params_info {
                    let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                    inner_env.insert(
                        pname,
                        Binding::Val {
                            var: pv.clone(),
                            is_float: is_flt,
                            is_array: is_arr,
                        },
                    );
                    inner_scope.insert(pv.clone());
                    raw_param_vars.push(pv);
                }

                let key = format!("{}@{}", self.input_index, dd.span.start.offset);
                self.note_local_types(&lifted_sym, &key);
                let own = type_params_of(dd);
                let types = self.bind_types(&key, &own, &mut inner_env, &mut inner_scope);
                types.before(&mut raw_param_vars);

                self.note_param_types(dd, &raw_param_vars[types.count()..]);
                if let Some(ty) = dd
                    .child_rule("Type")
                    .map(|t| parse_scala_type(t, &self.current_type_params))
                    .and_then(|ty| self.library_ty(ty))
                {
                    self.var_tys.insert(lifted_sym.clone(), ty);
                }

                // Collect captures without knowing self-caps yet: lower first with temporary empty caps,
                // then rewrite self calls inside body once free vars are discovered!
                let self_bind_tmp = Binding::LocalFn {
                    sym: lifted_sym.clone(),
                    caps: Vec::new(),
                    ret_float,
                };
                inner_env.insert(raw_name.clone(), self_bind_tmp);

                let Some(body_n) = dd.child_rule("Body") else {
                    return self.reject_expr(dd);
                };
                let saved_funcs = self.funcs.len();
                let saved_type_functions = self.type_functions.borrow().clone();
                let tmp_body = self.lower_def_body(body_n, &inner_env, &inner_scope)?;

                let mut body_bound = BTreeSet::new();
                for pv in &raw_param_vars {
                    body_bound.insert(pv.clone());
                }
                let mut fvs = BTreeSet::new();
                collect_free_vars(&tmp_body, &body_bound, &mut fvs);
                let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();

                // Re-lower with actual `caps` if non-empty so recursive calls forward captures,
                // dropping any orphaned closures/helpers emitted during the discovery pass.
                let final_body = if caps.is_empty() {
                    tmp_body
                } else {
                    self.funcs.truncate(saved_funcs);
                    *self.type_functions.borrow_mut() = saved_type_functions;
                    inner_env.insert(
                        raw_name.clone(),
                        Binding::LocalFn {
                            sym: lifted_sym.clone(),
                            caps: caps.clone(),
                            ret_float,
                        },
                    );
                    self.lower_def_body(body_n, &inner_env, &inner_scope)?
                };

                let mut full_params = caps.clone();
                full_params.extend(raw_param_vars);
                self.fn_ret_float.insert(lifted_sym.clone(), ret_float);
                self.funcs.push(simple_fn(
                    lifted_sym.clone(),
                    false,
                    full_params,
                    final_body,
                ));

                let mut env2 = env.clone();
                env2.insert(
                    raw_name,
                    Binding::LocalFn {
                        sym: lifted_sym,
                        caps,
                        ret_float,
                    },
                );
                return self.lower_block_stats(rest, &env2, scope);
            }
            if def.child_rule("TypeDef").is_none() {
                return self.reject_expr(decl_node(def));
            }
            return self.lower_block_stats(rest, env, scope);
        }

        if let Some(expr_node) = stat.child_rule("Expr") {
            let head = self.lower_expr(expr_node, env, scope)?;
            if rest.is_empty() {
                return Ok(head);
            }
            let tmp = self.fresh.fresh("_seq");
            let tail = self.lower_block_stats(rest, env, scope)?;
            return Ok(TypedExpr {
                is_str: tail.is_text(),
                expr: let_in(tmp, head.expr, tail.expr),
                is_float: tail.is_float,
                is_array: tail.is_array,
                is_fn: tail.is_fn,
                class_sym: tail.class_sym,
                ty: tail.ty,
                full: Ty::Undetermined,
            });
        }

        if stat.child_rule("EndMarker").is_none() {
            return self.reject_expr(decl_node(stat));
        }
        self.lower_block_stats(rest, env, scope)
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let value = if self.free_placeholders(node).is_empty() {
            self.lower_expr_value(node, env, scope)?
        } else {
            self.lower_maybe_placeholder(node, None, env, scope)?
        };
        Ok(self.typed_node(node, value))
    }

    fn lower_expr_value(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // A context function (`?=>`) takes its arguments from the givens, not from a call.
        if !has_symbol(node, "?=>")
            && let Some(fp) = node.child_rule("FunParams")
            && let Some(body) = node.child_rule("Body")
        {
            let mut env2 = env.clone();
            let mut scope2 = scope.clone();
            let pvars = self.bind_fun_params(fp, &mut env2, &mut scope2);
            let body_te =
                self.inside(Place::Closure, |ctx| ctx.lower_body(body, &env2, &scope2))?;
            let body_ty = body_te.known_type();
            let (pvars, body_e) = self.untupled(fp, pvars, body_te.expr);
            let fn_ty = if body_ty == Ty::Undetermined {
                Ty::Undetermined
            } else {
                Ty::arrows(vec![Ty::Undetermined; pvars.len()], body_ty)
            };
            return Ok(TypedExpr::func(
                self.lift_closure(pvars, body_e, scope),
                fn_ty,
            ));
        }
        if let Some(e1) = node.child_rule("Expr1") {
            return self.lower_expr1(e1, env, scope);
        }
        self.reject_expr(node)
    }

    /// An `InfixExpr` in a `PostfixExpr`. A postfix operator is not lowered.
    fn lower_postfix_expr(
        &mut self,
        pf: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(op) = pf.child_rule("Id") {
            return self.reject(unsupported_operator(op, &node_id_text(op)));
        }
        match pf.child_rule("InfixExpr") {
            Some(inf) => {
                let value = self.lower_infix_expr(inf, env, scope)?;
                Ok(self.typed_node(pf, value))
            }
            None => self.reject_expr(pf),
        }
    }

    /// `finally`: the closure `_fin` runs once, after the value or before the exception goes on.
    fn lower_finally(
        &mut self,
        value: TypedExpr,
        fin: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let param = self.fresh.fresh("_finp");
        let mut inner = scope.clone();
        inner.insert(param.clone());
        let body = self
            .inside(Place::Finally, |ctx| ctx.lower_body(fin, env, &inner))?
            .expr;
        let clo = self.lift_closure(vec![param], body, scope);
        let run = |v: &str| call_closure(var(v), vec![unit()]); // default: an unused argument
        let fin_v = self.fresh.fresh("_fin");
        let ex_v = self.fresh.fresh("_ex");
        let val_v = self.fresh.fresh("_val");
        let rethrow = let_in(
            self.fresh.fresh("_seq"),
            run(&fin_v),
            throw_expr(var(&ex_v)),
        );
        let expr = let_in(
            fin_v.clone(),
            clo,
            let_in(
                val_v.clone(),
                try_catch(value.expr, ex_v, rethrow),
                let_in(self.fresh.fresh("_seq"), run(&fin_v), var(&val_v)),
            ),
        );
        Ok(TypedExpr { expr, ..value })
    }

    fn lower_expr1(
        &mut self,
        e1: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ife) = e1.child_rule("IfExpr")
            && let Some(ifr) = ife.child_rule("IfRest")
        {
            return self.lower_if_rest(ifr, env, scope);
        }
        if let Some(wr) = e1.child_rule("WhileRest") {
            return self.lower_while_rest(wr, env, scope);
        }
        if e1.has_token("try") {
            let bodies = e1.child_rules("Body");
            let Some(b0) = bodies.first() else {
                return self.reject_expr(e1);
            };
            if bodies.len() == 1 && e1.child_rule("Catches").is_none() {
                return self.lower_body(b0, env, scope);
            }
            let mut try_body = self.inside(Place::Inside, |ctx| ctx.lower_body(b0, env, scope))?;
            let returns;
            let after_catch = if let Some(ct) = e1.child_rule("Catches") {
                let Some(cb) = ct.child_rule("CatchBody") else {
                    return self.reject_expr(ct);
                };
                let ex_v = self.fresh.fresh("_ex");
                let mut s2 = scope.clone();
                s2.insert(ex_v.clone());
                let mut handler_e = self.inside(Place::Inside, |ctx| {
                    ctx.lower_catch_body(cb, &ex_v, env, &s2)
                })?;
                returns = self.leave_try(&mut try_body.expr, Some(&mut handler_e))?;
                TypedExpr {
                    is_str: try_body.is_text(),
                    expr: try_catch(try_body.expr, ex_v, handler_e),
                    is_float: try_body.is_float,
                    is_array: try_body.is_array,
                    is_fn: try_body.is_fn,
                    class_sym: try_body.class_sym,
                    ty: try_body.ty,
                    full: Ty::Undetermined,
                }
            } else {
                returns = self.leave_try(&mut try_body.expr, None)?;
                try_body
            };
            let value = match bodies.get(1) {
                Some(fin) => self.lower_finally(after_catch, fin, env, scope)?,
                None => after_catch,
            };
            return if returns {
                self.after_try(e1, value)
            } else {
                Ok(value)
            };
        }
        if e1.has_token("throw")
            && let Some(b) = e1.child_rule("Body")
        {
            let arg = self.lower_body(b, env, scope)?.expr;
            return Ok(TypedExpr::scalar(throw_expr(arg)));
        }
        if e1.has_token("return") {
            let value = match e1.child_rule("Body") {
                Some(b) => self.lower_body(b, env, scope)?.expr,
                None => unit(), // default: `return` gives `()`
            };
            return Ok(TypedExpr::scalar(self.lower_return(e1, value)?));
        }
        if !e1.has_token("macro")
            && let Some(pf) = e1.child_rule("PostfixExpr")
        {
            // Assignment: PostfixExpr '=' Body
            if let Some(rhs_body) = e1.child_rule("Body") {
                let rhs = self.lower_body(rhs_body, env, scope)?;
                let target = pf
                    .child_rule("InfixExpr")
                    .filter(|inf| {
                        pf.child_rule("Id").is_none() && inf.child_rule("InfixTail").is_none()
                    })
                    .and_then(|inf| inf.child_rule("PrefixExpr"))
                    .ok_or_else(|| unsupported_assign_target(pf))?;
                let place = self.lower_assign_place(target, env, scope)?;
                // An integer literal assigned to a `Double`.
                let widen = place.current.is_float
                    && !rhs.is_float
                    && matches!(rhs.ty.head_con(), Some("Int" | "Long"));
                let value = promote_if_needed(rhs.expr, false, widen);
                return self.store(place, value, target);
            }
            // A type or an annotation after `:` does not change the value; `_*` does.
            if let Some(asc) = e1.child_rule("Ascription").filter(|a| has_symbol(a, "*")) {
                return self.reject_expr(asc);
            }
            return self.lower_postfix_expr(pf, env, scope);
        }
        self.reject_expr(e1)
    }

    /// The place named by the left side of an assignment (Scala 3 specification, 6.15 and
    /// 6.12.4). A form that is not known is an error, never a silent no-op.
    fn lower_assign_place(
        &mut self,
        target: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<AssignPlace, String> {
        let unsupported = || unsupported_assign_target(target);
        let se = target
            .child_rule("SimpleExpr")
            .filter(|_| target.child_rule("PrefixOperator").is_none())
            .ok_or_else(unsupported)?;
        let se0 = se.child_rule("SimpleExpr0").ok_or_else(unsupported)?;
        let tails = se.child_rules("SimpleExprTail");

        let Some((last, init)) = tails.split_last() else {
            let id = se0
                .child_rule("SimpleRef")
                .filter(|sr| !has_kw(sr, "this") && !has_kw(sr, "super"))
                .and_then(|sr| sr.child_rule("Id"))
                .map(node_id_text)
                .ok_or_else(unsupported)?;
            return self.variable_place(&id, env, se0)?.ok_or_else(unsupported);
        };

        if last.has_token(".")
            && let Some(id_n) = last.child_rule("Id")
        {
            let field = node_id_text(id_n);
            if let Some(sr) = se0.child_rule("SimpleRef") {
                if has_kw(sr, "super") {
                    return Err(unsupported());
                }
                if qualified_this(sr).is_none()
                    && let Some(base) = sr.child_rule("Id").map(node_id_text)
                    && !env.contains_key(&base)
                    && init
                        .iter()
                        .all(|t| t.has_token(".") && t.child_rule("Id").is_some())
                {
                    let mut path = vec![base];
                    path.extend(
                        tails
                            .iter()
                            .filter_map(|t| t.child_rule("Id"))
                            .map(node_id_text),
                    );
                    if let Some((n, used)) = self.resolve_qualified(&path, is_value_kind)
                        && used == path.len()
                    {
                        if !self.is_top_level_var(&n.symbol) {
                            return Err(unsupported());
                        }
                        return Ok(AssignPlace {
                            lets: Vec::new(),
                            current: self.value_of_resolved_checked(&n, se0)?,
                            to: AssignTo::TopLevel(n.symbol),
                        });
                    }
                }
            }
            let recv = self.lower_simple_expr_tails(se0, init, env, scope)?;
            return self.field_place(recv, field, last)?.ok_or_else(unsupported);
        }

        if let Some(args_n) = last.child_rule("ArgumentExprs") {
            let recv = self.lower_simple_expr_tails(se0, init, env, scope)?;
            let is_function = match &recv.expr {
                FrontendExpr::Var(v) => !scope.contains(v),
                e => matches!(e, FrontendExpr::Closure { .. }),
            };
            if is_function {
                return Err(unsupported());
            }
            let args = self.extract_arg_exprs(args_n, env, scope)?;
            return self.element_place(recv, args, last).ok_or_else(unsupported);
        }
        Err(unsupported())
    }

    fn is_top_level_var(&self, symbol: &str) -> bool {
        self.val_metas
            .get(symbol)
            .is_some_and(|v| v.0 == ScalaValKind::Var)
    }

    /// The place of a name alone; `None` for a name that is not a `var`.
    fn variable_place(
        &mut self,
        id: &str,
        env: &BTreeMap<String, Binding>,
        node: &CstNode,
    ) -> Result<Option<AssignPlace>, String> {
        let place = |to, current| AssignPlace {
            lets: Vec::new(),
            to,
            current,
        };
        let Some(b) = env.get(id) else {
            let Some(n) = self.resolve_name(id, is_value_kind, node)? else {
                return Ok(None);
            };
            if !self.is_top_level_var(&n.symbol) {
                return Ok(None);
            }
            let current = self.value_of_resolved_checked(&n, node)?;
            return Ok(Some(place(AssignTo::TopLevel(n.symbol), current)));
        };
        match b {
            Binding::MutCell { cell, .. } => {
                let current = self.eval_binding(b);
                Ok(Some(place(AssignTo::Cell(var(cell)), current)))
            }
            // A `var` that the methods of an anonymous class write: the field holds its `Ref`.
            Binding::InstanceField { owner_sym, .. } if owner_sym.starts_with("_cap_mut_") => {
                let mut current = self.eval_binding(b);
                let FrontendExpr::Prim {
                    op: PrimOp::RefGet,
                    args,
                    ..
                } = &mut current.expr
                else {
                    return Ok(None);
                };
                // The `Ref` is read once: the read and the write must not share binders.
                let cell = self.fresh.fresh("_cell");
                let field = std::mem::replace(&mut args[0], var(&cell));
                Ok(Some(AssignPlace {
                    lets: vec![(cell.clone(), field)],
                    to: AssignTo::Cell(var(&cell)),
                    current,
                }))
            }
            Binding::InstanceField {
                owner_sym,
                name,
                is_var: true,
                is_float,
                is_array,
                is_str,
                outer_depth,
            } => {
                let Some((recv_expr, _)) = self.outer_receiver(*outer_depth) else {
                    return Ok(None);
                };
                let rv = self.fresh.fresh("_recv");
                let raw_get = vt_call(
                    var(&rv),
                    vt_key_field_get(owner_sym, name),
                    Vec::new(),
                    Vec::new(),
                    &mut self.fresh,
                );
                let ty = self
                    .class_metas
                    .get(owner_sym)
                    .and_then(|m| field_of(m, name))
                    .map(|f| crate::typeck::parse_type_text(&f.ty, &self.current_type_params));
                let current = match ty {
                    Some(ty) => self.with_field_ty(raw_get, ty),
                    None => TypedExpr {
                        expr: raw_get,
                        is_float: *is_float,
                        is_array: *is_array,
                        is_str: *is_str,
                        is_fn: false,
                        class_sym: None,
                        ty: Ty::Undetermined,
                        full: Ty::Undetermined,
                    },
                };
                Ok(Some(AssignPlace {
                    lets: vec![(rv.clone(), recv_expr)],
                    current,
                    to: AssignTo::Field(var(&rv), name.clone(), Vec::new()),
                }))
            }
            // `def x_=(v)` next to `def x`.
            Binding::InstanceMethod {
                name, outer_depth, ..
            } => {
                let Some((recv_expr, cls)) = self.outer_receiver(*outer_depth) else {
                    return Ok(None);
                };
                let mut recv = TypedExpr::scalar(recv_expr);
                recv.class_sym = Some(cls);
                self.field_place(recv, name.clone(), node)
            }
            _ => Ok(None),
        }
    }

    fn with_field_ty(&self, expr: FrontendExpr, ty: Ty) -> TypedExpr {
        let head = ty.head_con().unwrap_or_default().to_owned();
        TypedExpr {
            expr,
            is_float: is_float_type_text(&head),
            is_array: head == "Array",
            is_str: head == "String",
            is_fn: false,
            class_sym: if head.is_empty() || is_primitive_type(&ty) {
                None
            } else {
                self.resolve_class_by_parts(&[head])
            },
            ty,
            full: Ty::Undetermined,
        }
    }

    /// The type of the member `name` that can be assigned in the class `sym` or in one of its
    /// ancestors.
    fn assignable_member(&self, sym: &str, name: &str) -> Option<Ty> {
        let setter = format!("{name}_=");
        linearized_ancestors(sym, &self.class_metas)
            .iter()
            .filter_map(|s| self.class_metas.get(s))
            .find_map(|m| {
                if let Some(f) = field_of(m, name).filter(|f| f.is_var) {
                    return Some(crate::typeck::parse_type_text(&f.ty, &BTreeSet::new()));
                }
                m.methods
                    .iter()
                    .any(|d| d.name == setter)
                    .then(|| self.method_result(sym, name))
            })
    }

    fn field_type(&self, sym: &str, name: &str) -> Option<Ty> {
        linearized_ancestors(sym, &self.class_metas)
            .iter()
            .filter_map(|s| self.class_metas.get(s))
            .find_map(|m| field_of(m, name))
            .map(|f| crate::typeck::parse_type_text(f.value_type(), &BTreeSet::new()))
    }

    /// The type of a field, or the result type of a method, of the class `sym`.
    fn member_type(&self, sym: &str, name: &str) -> Ty {
        self.field_type(sym, name)
            .unwrap_or_else(|| self.method_result(sym, name))
    }

    /// The written type of `super.name` in the class `sym`.
    fn super_member_type(&self, sym: &str, name: &str) -> Ty {
        linearized_ancestors(sym, &self.class_metas)
            .iter()
            .skip(1)
            .filter_map(|s| self.class_metas.get(s))
            .find_map(|m| {
                field_of(m, name)
                    .map(|f| &f.ty)
                    .or_else(|| m.methods.iter().find(|d| d.name == name).map(|d| &d.ret_ty))
            })
            .map_or(Ty::Undetermined, |ty| {
                crate::typeck::parse_type_text(ty, &BTreeSet::new())
            })
    }

    fn collect_pat_var_tys(&self, pat: &Pat, ty: &Ty, out: &mut BTreeMap<String, Ty>) {
        match pat {
            Pat::Var(name) => {
                if *ty != Ty::Undetermined {
                    out.insert(name.clone(), ty.clone());
                }
            }
            Pat::As(name, inner) => {
                if *ty != Ty::Undetermined {
                    out.insert(name.clone(), ty.clone());
                }
                self.collect_pat_var_tys(inner, ty, out);
            }
            Pat::Con { ctor, args, .. } => {
                let (head, ty_args) = ty.spine();
                let hc = head.head_con().unwrap_or_default();
                if ctor.starts_with("_Tuple") && hc == ctor {
                    for (arg_pat, arg_ty) in args.iter().zip(ty_args) {
                        self.collect_pat_var_tys(arg_pat, arg_ty, out);
                    }
                } else if ctor == "Some" && hc == "Option" && args.len() == 1 && ty_args.len() == 1
                {
                    self.collect_pat_var_tys(&args[0], ty_args[0], out);
                } else if ctor == "_Cons" && hc == "List" && args.len() == 2 && ty_args.len() == 1 {
                    self.collect_pat_var_tys(&args[0], ty_args[0], out);
                    self.collect_pat_var_tys(&args[1], ty, out);
                } else if let Some(meta) = self.class_metas.get(ctor) {
                    for (arg_pat, field) in args.iter().zip(&meta.ctor_params) {
                        let fty = crate::typeck::parse_type_text(&field.ty, &BTreeSet::new());
                        self.collect_pat_var_tys(arg_pat, &fty, out);
                    }
                }
            }
            _ => {}
        }
    }

    /// `expr` with the type `ty` if it is one that no type parameter can stand for.
    fn with_known_ty(&self, expr: FrontendExpr, ty: Ty) -> TypedExpr {
        let known = match &ty {
            Ty::App(head, elem) => {
                (head.head_con() == Some("Array") && is_primitive_type(elem))
                    || head.head_con().is_some_and(|h| {
                        h.starts_with("_Tuple")
                            || self.resolve_class_by_parts(&[h.to_owned()]).is_some()
                    })
                    || matches!(
                        head.head_con(),
                        Some(
                            "Option"
                                | "Vector"
                                | "Range"
                                | "Map"
                                | "MapView"
                                | "Set"
                                | "LazyList"
                                | "ArraySeq"
                                | "Iterator"
                                | "Iterable"
                        )
                    )
            }
            ty => {
                is_primitive_type(ty)
                    || ty
                        .head_con()
                        .is_some_and(|h| self.resolve_class_by_parts(&[h.to_owned()]).is_some())
                    || matches!(
                        ty.head_con(),
                        Some(
                            "Option"
                                | "Vector"
                                | "Range"
                                | "Map"
                                | "MapView"
                                | "Set"
                                | "LazyList"
                                | "ArraySeq"
                                | "Iterator"
                                | "Iterable"
                        )
                    )
            }
        };
        if known {
            self.with_field_ty(expr, ty)
        } else {
            TypedExpr::scalar(expr)
        }
    }

    /// The written result type of a method of the class `sym` or of its ancestors.
    fn method_result(&self, sym: &str, name: &str) -> Ty {
        linearized_ancestors(sym, &self.class_metas)
            .iter()
            .filter_map(|s| self.class_metas.get(s))
            .flat_map(|m| &m.methods)
            .find(|d| d.name == name)
            .map(|d| crate::typeck::parse_type_text(&d.ret_ty, &BTreeSet::new()))
            .unwrap_or(Ty::Undetermined)
    }

    /// `recv.field`.
    fn field_place(
        &mut self,
        recv: TypedExpr,
        field: String,
        node: &CstNode,
    ) -> Result<Option<AssignPlace>, String> {
        let known = recv.class_sym.as_deref();
        let cases = self.assignable_cases(known, &field);
        if cases.is_empty() {
            return Ok(self.instance_place(recv, field));
        }
        let rv = self.fresh.fresh("_recv");
        let bound = TypedExpr {
            expr: var(&rv),
            ..recv
        };
        let mut current = self.lower_property(bound, &field, node)?;
        if !is_primitive_type(&current.ty) {
            let mut types = cases.iter().filter_map(|l| {
                let (f, _) = l.fields.iter().find(|(f, _)| f.name == field)?;
                Some(crate::typeck::parse_type_text(&f.ty, &BTreeSet::new()))
            });
            if let Some(ty) = types.next()
                && types.all(|t| t == ty)
            {
                current = self.with_field_ty(current.expr, ty);
            }
        }
        Ok(Some(AssignPlace {
            current,
            to: AssignTo::Field(var(&rv), field, cases),
            lets: vec![(rv, recv.expr)],
        }))
    }

    /// `recv.field` of an instance of a class.
    fn instance_place(&mut self, recv: TypedExpr, field: String) -> Option<AssignPlace> {
        let has_cells = |m: &ScalaClassMeta| matches!(m.kind, ClassKind::Class | ClassKind::Trait);
        let ty = match recv.class_sym.as_ref().and_then(|s| {
            self.class_metas
                .get(s)
                .or_else(|| self.class_metas.get(&obj_meta_key(s)))
        }) {
            Some(m) => {
                let object_setter = m.kind == ClassKind::Object
                    && m.emits_class_runtime()
                    && field_of(m, &field).is_none();
                if !has_cells(m) && !object_setter {
                    return None;
                }
                self.assignable_member(&m.symbol, &field)?
            }
            None => {
                let mut found: Option<Ty> = None;
                for m in self.class_metas.values() {
                    if field_of(m, &field).is_none_or(|f| !f.is_var)
                        && !m.methods.iter().any(|d| d.name == format!("{field}_="))
                    {
                        continue;
                    }
                    if !has_cells(m) {
                        return None;
                    }
                    let ty = self.assignable_member(&m.symbol, &field)?;
                    found = Some(match found {
                        Some(t) if t != ty => Ty::Undetermined,
                        _ => ty,
                    });
                }
                found?
            }
        };
        let rv = self.fresh.fresh("_recv");
        let read = vt_call(
            var(&rv),
            vt_key_method(&field),
            Vec::new(),
            Vec::new(),
            &mut self.fresh,
        );
        Some(AssignPlace {
            current: self.with_field_ty(read, ty),
            to: AssignTo::Field(var(&rv), field, Vec::new()),
            lets: vec![(rv, recv.expr)],
        })
    }

    /// `recv(args)`: an element of an array, or `update` of a class.
    fn element_place(
        &mut self,
        recv: TypedExpr,
        args: Vec<TypedExpr>,
        node: &CstNode,
    ) -> Option<AssignPlace> {
        let is_class = recv.class_sym.is_some();
        // Only an array is written without `update`.
        let is_array = recv.is_array
            || recv.ty.head_con() == Some("Array")
            || (!is_class
                && !recv.is_text()
                && !recv.is_float
                && !self.all_class_members.contains("update"));
        let updated = recv.class_sym.as_ref().and_then(|c| {
            linearized_ancestors(c, &self.class_metas)
                .into_iter()
                .find(|s| {
                    self.class_metas.get(s).is_some_and(|m| {
                        matches!(m.kind, ClassKind::Class | ClassKind::Trait)
                            && m.methods.iter().any(|d| d.name == "update")
                    })
                })
        });
        let known =
            is_class || is_not_scalar(&recv) || recv.is_float || is_primitive_type(&recv.ty);
        let unknown = !is_array && !known;
        if !(is_array && args.len() == 1 || updated.is_some() || unknown) {
            return None;
        }
        let rv = self.fresh.fresh("_recv");
        let mut lets = vec![(rv.clone(), recv.expr.clone())];
        let args: Vec<TypedExpr> = args
            .into_iter()
            .map(|a| {
                let v = self.fresh.fresh("_idx");
                let bound = TypedExpr {
                    expr: var(&v),
                    ..a.clone()
                };
                lets.push((v, a.expr));
                bound
            })
            .collect();
        let bound = TypedExpr {
            expr: var(&rv),
            ..recv
        };
        if unknown {
            return Some(AssignPlace {
                lets,
                current: TypedExpr::scalar(self.stop(&stop_at_unknown(node))),
                to: AssignTo::Unknown,
            });
        }
        if is_array && !is_class {
            let elem = match &bound.ty {
                Ty::App(_, t) => (**t).clone(),
                _ => Ty::Undetermined,
            };
            let idx = args[0].expr.clone();
            let read = self.array_get(var(&rv), idx.clone());
            return Some(AssignPlace {
                lets,
                current: self.with_field_ty(read, elem),
                to: AssignTo::Element(var(&rv), idx),
            });
        }
        let ty = self.method_result(bound.class_sym.as_deref()?, "apply");
        let read = self
            .lower_method_call(bound.clone(), "apply", args.clone(), node)
            .ok()?;
        Some(AssignPlace {
            lets,
            current: self.with_field_ty(read.expr, ty),
            to: AssignTo::Update(bound, args),
        })
    }

    fn store(
        &mut self,
        place: AssignPlace,
        value: FrontendExpr,
        target: &CstNode,
    ) -> Result<TypedExpr, String> {
        let expr = match place.to {
            AssignTo::Cell(cell) => prim(PrimOp::RefSet, vec![cell, value]),
            AssignTo::Field(recv, name, cases) if cases.is_empty() => vt_call(
                recv,
                vt_key_setter(&name),
                vec![value],
                Vec::new(),
                &mut self.fresh,
            ),
            AssignTo::Field(recv, name, cases) => {
                let v = self.fresh.fresh("_value");
                let alts = self.set_alts(&cases, &name, &v);
                let key = vt_key_setter(&name);
                let set = vt_call(recv, key, vec![var(&v)], alts, &mut self.fresh);
                let_in(v, value, set)
            }
            AssignTo::TopLevel(symbol) => {
                perform(None, format!("{symbol}{VAL_SET_OP_SUFFIX}"), vec![value])
            }
            AssignTo::Element(arr, idx) => self.array_set(arr, idx, value),
            AssignTo::Unknown => {
                let stop = self.stop(&stop_at_unknown(target));
                let_in(self.fresh.fresh("_seq"), value, stop)
            }
            AssignTo::Update(recv, mut args) => {
                if recv.class_sym.is_none() {
                    return Err(unsupported_assign_target(target));
                }
                args.push(TypedExpr::scalar(value));
                self.lower_method_call(recv, "update", args, target)?.expr
            }
        };
        Ok(TypedExpr::scalar(bind_all(place.lets, expr)))
    }

    /// `l op= r` is `l.op=(r)` if `l` has that member, and `l = l op r` if not. The parts of
    /// `l` run once.
    fn lower_compound_assign(
        &mut self,
        target: &CstNode,
        op: &str,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let place = match self.lower_assign_place(target, env, scope) {
            Ok(place) => place,
            Err(err) => {
                let recv = self.lower_prefix_expr(target, env, scope)?;
                if self.has_member(&recv, op) {
                    return self.lower_method_call(recv, op, vec![rhs], target);
                }
                return Err(err);
            }
        };
        let AssignPlace { lets, to, current } = place;
        let mut current = self.typed_node(target, current);
        if self.has_member(&current, op) {
            let call = self.lower_method_call(current, op, vec![rhs], target)?;
            return Ok(TypedExpr {
                expr: bind_all(lets, call.expr),
                ..call
            });
        }
        let infix = &op[..op.len() - 1];
        let value = if let Some(value) = self.big_infix(&current, infix, &rhs) {
            value.expr
        } else if self.has_member(&current, infix) {
            self.lower_method_call(current, infix, vec![rhs], target)?
                .expr
        } else if infix == "::" {
            self.infix(rhs, infix, current)
                .ok_or_else(|| unsupported_assign_target(target))?
                .expr
        } else {
            let variable = !matches!(
                to,
                AssignTo::Field(..) | AssignTo::Element(..) | AssignTo::Update(..)
            );
            // `l op r` must have the type of `l`, so a known right side gives the type of `l`.
            if !is_primitive_type(&current.ty) && !current.is_str && !current.is_float {
                if current.class_sym.is_some() || matches!(current.ty, Ty::App(..)) {
                    return Err(unsupported_assign_target(target));
                }
                if infix == "+" && rhs.is_text() {
                    current.is_str = true;
                } else if rhs.is_float {
                    current.is_float = true;
                } else if !variable {
                    return Err(unsupported_assign_target(target));
                }
            }
            let known = if current.is_text() {
                infix == "+"
            } else if rhs.is_text() {
                false
            } else if current.is_float || rhs.is_float {
                matches!(infix, "+" | "-" | "*" | "/")
            } else {
                matches!(
                    infix,
                    "+" | "-"
                        | "*"
                        | "/"
                        | "%"
                        | "&"
                        | "|"
                        | "^"
                        | "<<"
                        | ">>"
                        | ">>>"
                        | "&&"
                        | "||"
                )
            };
            if !known {
                return Err(unsupported_assign_target(target));
            }
            self.infix(current, infix, rhs)
                .ok_or_else(|| unsupported_assign_target(target))?
                .expr
        };
        let place = AssignPlace {
            lets,
            to,
            current: TypedExpr::scalar(unit()), // default: `store` does not read it
        };
        self.store(place, value, target)
    }

    /// Whether a value of a known type has the method `name` with one argument.
    fn has_member(&self, recv: &TypedExpr, name: &str) -> bool {
        if let Some(c) = &recv.class_sym
            && linearized_ancestors(c, &self.class_metas)
                .iter()
                .filter_map(|s| self.class_metas.get(s))
                .any(|m| m.methods.iter().any(|d| d.name == name))
        {
            return true;
        }
        recv.ty != Ty::Undetermined && self.has_extension(recv, name, 1)
    }

    fn lower_if_rest(
        &mut self,
        ifr: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cond = if let Some(e) = ifr.child_rule("Expr") {
            self.lower_expr(e, env, scope)?.expr
        } else if let Some(b0) = ifr.child_rule("Body") {
            self.lower_body(b0, env, scope)?.expr
        } else {
            return self.reject_expr(ifr);
        };
        let bodies = ifr.child_rules("Body");
        let then_b = if ifr.child_rule("Expr").is_some() {
            bodies.first().copied()
        } else {
            bodies.get(1).copied()
        };
        let Some(then_b) = then_b else {
            return self.reject_expr(ifr);
        };
        let then_t = self.lower_body(then_b, env, scope)?;
        let else_t = if let Some(ep) = ifr.child_rule("ElsePart")
            && let Some(eb) = ep.child_rule("Body")
        {
            self.lower_body(eb, env, scope)?
        } else {
            TypedExpr::scalar(unit()) // default: an `if` without `else` gives `()`
        };
        Ok(TypedExpr {
            is_str: then_t.is_text() || else_t.is_text(),
            expr: if_else(cond, then_t.expr, else_t.expr),
            is_float: then_t.is_float || else_t.is_float,
            is_array: then_t.is_array || else_t.is_array,
            is_fn: then_t.is_fn || else_t.is_fn,
            class_sym: then_t.class_sym.or(else_t.class_sym),
            ty: if !matches!(then_t.ty, Ty::Undetermined) {
                then_t.ty
            } else {
                else_t.ty
            },
            full: Ty::Undetermined,
        })
    }

    fn lower_while_rest(
        &mut self,
        wr: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cond = if let Some(e) = wr.child_rule("Expr") {
            self.inside(Place::Condition, |ctx| ctx.lower_expr(e, env, scope))?
                .expr
        } else if let Some(b0) = wr.child_rule("Body") {
            self.inside(Place::Condition, |ctx| ctx.lower_body(b0, env, scope))?
                .expr
        } else {
            return self.reject_expr(wr);
        };
        let bodies = wr.child_rules("Body");
        let body_n = if wr.child_rule("Expr").is_some() {
            bodies.first().copied()
        } else {
            bodies.get(1).copied()
        };
        let Some(body_n) = body_n else {
            return self.reject_expr(wr);
        };
        let body_e = self.inside(Place::Inside, |ctx| ctx.lower_body(body_n, env, scope))?;
        Ok(TypedExpr::scalar(self.leave_loop(wr, cond, body_e.expr)?))
    }

    fn lower_catch_body(
        &mut self,
        cb: &CstNode,
        ex_v: &str,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let cases = cb
            .child_rule("BlockExpr")
            .or(cb.child_rule("IndentCases"))
            .and_then(|c| c.child_rule("CaseClauses"));
        let mut clauses = Vec::new();
        if let Some(cc) = cases {
            collect_list_nodes(cc, "CaseClause", "CaseMore", "CaseClauses", &mut clauses);
        } else if let Some(ec) = cb.child_rule("ExprCaseClause") {
            clauses.push(ec);
        } else {
            // `catch f`: a function that takes the exception.
            return Ok(self.reject_expr(cb)?.expr);
        }
        self.lower_clauses(ex_v, &clauses, Clauses::Exceptions, env, scope)
    }

    fn lower_infix_expr(
        &mut self,
        inf: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let value = self.lower_infix_expr_value(inf, env, scope)?;
        Ok(self.typed_node(inf, value))
    }

    fn lower_infix_expr_value(
        &mut self,
        inf: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(first_pre) = inf.child_rule("PrefixExpr") else {
            return self.reject_expr(inf);
        };
        let mut rest = Vec::new();
        for tail in inf.child_rules("InfixTail") {
            let Some(op_n) = tail.child_rule("InfixOp") else {
                return self.reject_expr(tail);
            };
            let op = op_n.collect_text().trim().to_owned();
            let Some(rhs) = tail
                .child_rule("PrefixExpr")
                .or_else(|| tail.child_rule("ColonArgument"))
            else {
                return self.reject_expr(tail);
            };
            rest.push((op, op_n, rhs));
        }

        // An assignment operator binds weaker than all others: `x += a + b` is `x += (a + b)`.
        if let Some(at) = rest.iter().position(|(op, _, _)| is_assign_op(op)) {
            if at > 0
                || rest[1..].iter().any(|(op, _, _)| is_assign_op(op))
                || inf.child_rule("MatchClause").is_some()
            {
                return Err(unsupported_assign_target(first_pre));
            }
            let (op, _, rhs) = &rest[0];
            let rhs = self.lower_infix_chain(&rest[1..], env, scope, |ctx| {
                ctx.lower_infix_operand(rhs, env, scope)
            })?;
            return self.lower_compound_assign(first_pre, op, rhs, env, scope);
        }

        let mut base = self.lower_infix_chain(&rest, env, scope, |ctx| {
            ctx.lower_prefix_expr(first_pre, env, scope)
        })?;

        // Match clauses after infix expr (`e match ...`)
        for mc in inf.child_rules("MatchClause") {
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let Some(cc) = match_cases(mc) else {
                return self.reject_expr(mc);
            };
            let is_written = is_tuple(&base.expr);
            self.var_tys
                .insert(sv.clone(), overload_argument_type(&base));
            let match_expr = self.lower_match_cases(&sv, cc, is_written, env, &s2)?;
            base = TypedExpr::scalar(let_in(sv, base.expr, match_expr));
        }

        Ok(base)
    }

    fn lower_infix_chain(
        &mut self,
        rest: &[(String, &CstNode, &CstNode)],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        lower_first: impl FnOnce(&mut Self) -> Result<TypedExpr, String>,
    ) -> Result<TypedExpr, String> {
        if rest
            .iter()
            .any(|(_, at, _)| self.by_name_argument(at) == Some(true))
        {
            let first = lower_first(self)?;
            let mut remaining = rest;
            return self.lower_infix_ops(first, &mut remaining, 1, env, scope);
        }
        // Strict operands keep their lowering order, including the generated IR names (ADR 0316).
        let lowered: Vec<_> = rest
            .iter()
            .map(|(op, at, rhs)| {
                let rhs = self.lower_infix_operand(rhs, env, scope)?;
                Ok((op.clone(), (rhs, *at)))
            })
            .collect::<Result<_, String>>()?;
        let first = lower_first(self)?;
        let Some((_, (_, at))) = lowered.first() else {
            return Ok(first);
        };
        let mut error = None;
        let mut pos = 0;
        let (value, _) = fold_infix(
            (first, *at),
            &lowered,
            1,
            &mut pos,
            &scala_op_spec,
            &mut |(lhs, at), op, (rhs, op_at)| {
                let value = self.lower_strict_infix_op(&lhs, op, rhs, op_at, scope);
                let value = value.unwrap_or_else(|err| {
                    error.get_or_insert(err);
                    lhs
                });
                (value, at)
            },
        );
        error.map_or(Ok(value), Err)
    }

    fn lower_infix_operand(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_argument(node, scope, |ctx| match node.kind.as_str() {
            "ColonArgument" => ctx.lower_colon_arg(node, env, scope),
            _ => ctx.lower_prefix_expr(node, env, scope),
        })
    }

    /// Lower a precedence group, entering a closure before lowering a by-name operand.
    fn lower_infix_ops(
        &mut self,
        mut lhs: TypedExpr,
        rest: &mut &[(String, &CstNode, &CstNode)],
        min_prec: u8,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        while let Some(((op, at, rhs), tail)) = rest.split_first() {
            let (prec, right_assoc) = scala_op_spec(op);
            if prec < min_prec {
                break;
            }
            *rest = tail;
            let next_prec = if right_assoc { prec } else { prec + 1 };
            let mut lower_rhs = |ctx: &mut Self| {
                let first = ctx.lower_infix_operand(rhs, env, scope)?;
                ctx.lower_infix_ops(first, rest, next_prec, env, scope)
            };
            lhs = if self.by_name_argument(at) == Some(true) {
                let arg = self.lower_argument(at, scope, |ctx| {
                    let rhs = lower_rhs(ctx)?;
                    Ok(ctx.typed_node(at, rhs))
                })?;
                self.infix_method(lhs, op, arg, at)?
            } else {
                let rhs = lower_rhs(self)?;
                self.lower_strict_infix_op(&lhs, op, rhs, at, scope)?
            };
        }
        Ok(lhs)
    }

    fn lower_strict_infix_op(
        &mut self,
        lhs: &TypedExpr,
        op: &str,
        rhs: TypedExpr,
        at: &CstNode,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(value) = self.infix(lhs.clone(), op, rhs.clone()) {
            return Ok(value);
        }
        let arg = self.lower_argument(at, scope, |_| Ok(rhs))?;
        self.infix_method(lhs.clone(), op, arg, at)
    }

    fn lower_prefix_expr(
        &mut self,
        pre: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let value = self.lower_prefix_expr_value(pre, env, scope)?;
        Ok(self.typed_node(pre, value))
    }

    fn lower_prefix_expr_value(
        &mut self,
        pre: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(se) = pre.child_rule("SimpleExpr") else {
            return self.reject_expr(pre);
        };
        let inner = self.lower_simple_expr(se, env, scope)?;
        if let Some(po) = pre.child_rule("PrefixOperator") {
            let op = po.collect_text();
            let is_big = inner.class_sym.as_deref() == Some(BIG_INT) && op.trim() == "-";
            if is_not_scalar(&inner) && !is_big || op.trim() == "~" && inner.is_float {
                return self.reject(unsupported_operator(po, op.trim()));
            }
            return Ok(match op.trim() {
                "-" => self.negated(inner),
                "!" => TypedExpr::boolean(if_else(inner.expr, bool_lit(false), bool_lit(true))), // default: `!`
                "~" => TypedExpr::scalar(prim(PrimOp::BitNot, vec![inner.expr])),
                "+" => inner,
                op => return self.reject(unsupported_operator(po, op)),
            });
        }
        Ok(inner)
    }

    fn lower_simple_expr(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(se0) = se.child_rule("SimpleExpr0") else {
            return self.reject_expr(se);
        };
        self.lower_simple_expr_tails(se0, &se.child_rules("SimpleExprTail"), env, scope)
    }

    /// `se0` followed by the first `tails` of a `SimpleExpr`.
    fn lower_simple_expr_tails(
        &mut self,
        se0: &CstNode,
        tails: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let value = self.lower_simple_expr_value(se0, tails, env, scope)?;
        let end = tails.last().unwrap_or(&se0).span.end.offset;
        Ok(self.typed((se0.span.start.offset, end), value))
    }

    fn lower_simple_expr_value(
        &mut self,
        se0: &CstNode,
        tails: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // Resolve dotted paths cleanly before dispatching calls / field access.
        let mut base_name_parts: Option<Vec<String>> = None;
        // The ends of the names in `base_name_parts`.
        let mut ends = vec![se0.span.end.offset];
        if tails.is_empty() {
            return self.lower_simple_expr0(se0, env, scope);
        }

        let starts_with_call = tails
            .iter()
            .find(|t| t.child_rule("ExprTypeArgs").is_none())
            .is_some_and(|t| t.child_rule("ArgumentExprs").is_some());
        let mut cur: Option<TypedExpr> = None;
        let mut i = 0;
        if let Some(sr) = se0.child_rule("SimpleRef") {
            if has_kw(sr, "super")
                && let Some(id_n) = sr.child_rules("Id").into_iter().last()
                && let Some(ref cur_cls) = self.current_class.clone()
                && let Some(ref this_v) = self.current_this.clone()
            {
                let member = node_id_text(id_n);
                let mut args = Vec::new();
                while i < tails.len() {
                    if tails[i].child_rule("ExprTypeArgs").is_some() {
                        i += 1;
                    } else if let Some(args_n) = tails[i].child_rule("ArgumentExprs") {
                        args.extend(self.extract_arg_exprs(args_n, env, scope)?);
                        i += 1;
                    } else {
                        break;
                    }
                }
                let call = vt_call(
                    var(this_v),
                    vt_key_super(cur_cls, &member),
                    args.into_iter().map(|a| a.expr).collect(),
                    Vec::new(),
                    &mut self.fresh,
                );
                cur = Some(self.with_known_ty(call, self.super_member_type(cur_cls, &member)));
            } else if sr.child_rule("ClassQualifier").is_none()
                && qualified_this(sr).is_none()
                && !has_kw(sr, "this")
                && !has_kw(sr, "super")
                && let Some(id) = sr.child_rule("Id").map(node_id_text)
            {
                if matches!(id.as_str(), "summon" | "implicitly")
                    && let Some(t0) = tails.first()
                    && let Some(eta) = t0.child_rule("ExprTypeArgs")
                {
                    let req_ty = eta
                        .child_rule("ExprTypeArg")
                        .and_then(|a| a.child_rule("TypeArg"))
                        .and_then(|ta| ta.child_rule("Type"))
                        .map(|t| parse_scala_type(t, &self.current_type_params))
                        .unwrap_or_else(|| {
                            let inner = eta
                                .collect_text()
                                .trim()
                                .trim_start_matches('[')
                                .trim_end_matches(']')
                                .to_owned();
                            crate::typeck::parse_type_text(&inner, &self.current_type_params)
                        });
                    let dict = self.resolve_implicit_for(&req_ty, se0)?;
                    let mut te = self.emit_resolved_dict(&dict);
                    te.ty = req_ty.clone();
                    if te.class_sym.is_none()
                        && let Some(hc) = ty_head_con(&req_ty)
                    {
                        te.class_sym = self.resolve_class_by_parts(&[hc.to_owned()]);
                    }
                    cur = Some(te);
                    i = 1;
                    if tails
                        .get(i)
                        .and_then(|t| t.child_rule("ArgumentExprs"))
                        .is_some_and(|a| a.find_all("ExprInParens").is_empty())
                    {
                        i += 1;
                    }
                } else if let Some(b) = env.get(&id) {
                    // A local `def` or instance method called with its parameter lists is a
                    // direct/method call, not a closure (ADR 0063, ADR 0070).
                    if matches!(b, Binding::LocalFn { .. } | Binding::InstanceMethod { .. })
                        && starts_with_call
                    {
                        base_name_parts = Some(vec![id]);
                    } else {
                        let end = se0.span.end.offset;
                        cur = Some(self.called(end, &id, |ctx| ctx.eval_binding(b)));
                    }
                } else if id != "Nil"
                    && id != "None"
                    && (starts_with_call
                        || !matches!(self.resolve_name(&id, is_value_kind, se0), Ok(Some(_))))
                {
                    base_name_parts = Some(vec![id]);
                }
            }
        }
        if cur.is_none() && base_name_parts.is_none() {
            cur = Some(self.lower_simple_expr0(se0, env, scope)?);
        }

        while i < tails.len() {
            let t = tails[i];
            let end = i.checked_sub(1).map_or(se0, |i| tails[i]).span.end.offset;
            cur = cur.map(|c| self.typed((se0.span.start.offset, end), c));
            if let Some(mcs) = t.child_rule("MatchCases") {
                let Some(cc) = match_cases(t) else {
                    return self.reject_expr(mcs);
                };
                if let Some(parts) = base_name_parts.take() {
                    cur = Some(self.lower_name_value(&parts, &ends, env, se0)?);
                }
                let scrutinee = cur.take().ok_or("match tail on unresolved path")?;
                let sv = self.fresh.fresh("_m");
                self.var_tys
                    .insert(sv.clone(), overload_argument_type(&scrutinee));
                let scrut = scrutinee.expr;
                let mut s2 = scope.clone();
                s2.insert(sv.clone());
                let me = self.lower_match_cases(&sv, cc, is_tuple(&scrut), env, &s2)?;
                cur = Some(TypedExpr::scalar(let_in(sv, scrut, me)));
                i += 1;
                continue;
            }

            if t.has_token(".")
                && let Some(id_n) = t.child_rule("Id")
            {
                let member = node_id_text(id_n);
                if let Some(parts) = &mut base_name_parts {
                    parts.push(member);
                    ends.push(t.span.end.offset);
                    i += 1;
                    continue;
                }
                let recv = cur.take().ok_or("member access missing receiver")?;
                // Look ahead for ArgumentExprs (method call like s.charAt(i) or obj.add[Int](1)(2))
                let mut j = i + 1;
                while j < tails.len() && tails[j].child_rule("ExprTypeArgs").is_some() {
                    j += 1;
                }
                if member == "copy"
                    && let Some(list) = tails.get(j).and_then(|t| t.child_rule("ArgumentExprs"))
                    && let Some(copy) = self.lower_copy(&recv, list, env, scope)?
                {
                    cur = Some(copy);
                    i = j + 1;
                    continue;
                }
                let name_at = t.span.end.offset;
                let place = (se0.span.start.offset, name_at);
                if j == i + 1
                    && (tails.get(j)).is_some_and(|t| t.child_rule("ArgumentExprs").is_some())
                    && self.is_typed(place)
                    && !recv.class_sym.as_deref().is_some_and(|csym| {
                        linearized_ancestors(csym, &self.class_metas)
                            .iter()
                            .filter_map(|s| self.class_metas.get(s))
                            .flat_map(|m| &m.methods)
                            .any(|d| d.name == member && d.arity == 0 && !d.param_lists.is_empty())
                    })
                {
                    // The member has no parameters: the arguments are those of its value.
                    cur = Some(self.called(name_at, &member, |ctx| {
                        ctx.lower_property(recv, &member, id_n)
                    })?);
                    i = j;
                    continue;
                }
                if j < tails.len() && tails[j].child_rule("ArgumentExprs").is_some() {
                    let mut args = Vec::new();
                    while j < tails.len() {
                        if tails[j].child_rule("ExprTypeArgs").is_some() {
                            j += 1;
                        } else if let Some(args_n) = tails[j].child_rule("ArgumentExprs") {
                            args.extend(self.extract_arg_exprs(args_n, env, scope)?);
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    cur = Some(self.called(name_at, &member, |ctx| {
                        ctx.lower_method_call(recv, &member, args, id_n)
                    })?);
                    i = j;
                    continue;
                }
                // Property access (.length, ._1, .toInt, case class field, or 0-arg method/val)
                cur = Some(self.called(name_at, &member, |ctx| {
                    ctx.lower_property(recv, &member, id_n)
                })?);
                i += 1;
                continue;
            }

            if let Some(args_n) = t.child_rule("ArgumentExprs") {
                if let Some([path @ .., last]) = base_name_parts.as_deref()
                    && last == "copy"
                    && !path.is_empty()
                    && self
                        .resolve_qualified(&[path, &["copy".to_owned()]].concat(), any_kind)
                        .is_none_or(|(_, used)| used <= path.len())
                {
                    let path = path.to_vec();
                    let recv = self.lower_name_value(&path, &ends, env, se0)?;
                    let recv = self.typed_part(se0, &ends, path.len(), recv);
                    if let Some(copy) = self.lower_copy(&recv, args_n, env, scope)? {
                        cur = Some(copy);
                        base_name_parts = None;
                        i += 1;
                        continue;
                    }
                }
                let exp_tys = if let Some(ref parts) = base_name_parts {
                    self.expected_param_tys_for_parts(parts, se0)
                } else if let Some(se0_sr) = se0.child_rule("SimpleRef")
                    && tails.len() == 1
                    && let Some(id_n) = se0_sr.child_rule("Id")
                {
                    self.expected_param_tys_for_parts(&[node_id_text(id_n)], se0)
                } else {
                    Vec::new()
                };
                let mut args = self.extract_arg_exprs_expected(args_n, &exp_tys, env, scope)?;
                let mut has_explicit_using = args_n
                    .child_rule("ParArgumentExprs")
                    .is_some_and(|pa| has_kw(pa, "using"));
                if let Some(parts) = base_name_parts.take() {
                    // A `def` with several parameter lists takes the lists that follow as
                    // one call; with fewer lists, it is a function of the others (ADR 0063).
                    let shape = self.callee_shape(&parts, env, se0)?;
                    if let Some((arity, _)) = shape {
                        while args.len() < arity
                            && let Some(next) =
                                tails.get(i + 1).and_then(|n| n.child_rule("ArgumentExprs"))
                        {
                            let offset = args.len();
                            let rem_exp = if offset < exp_tys.len() {
                                &exp_tys[offset..]
                            } else {
                                &[]
                            };
                            args.extend(
                                self.extract_arg_exprs_expected(next, rem_exp, env, scope)?,
                            );
                            i += 1;
                        }
                    }
                    // Consume any trailing explicit `(using ...)` clause if present.
                    if let Some(next) = tails.get(i + 1).and_then(|n| n.child_rule("ArgumentExprs"))
                        && next
                            .child_rule("ParArgumentExprs")
                            .is_some_and(|pa| has_kw(pa, "using"))
                    {
                        args.extend(self.extract_arg_exprs(next, env, scope)?);
                        has_explicit_using = true;
                        i += 1;
                    }
                    cur = Some(match shape {
                        Some((arity, lists)) if args.len() < arity => {
                            // Without the sizes of the lists, the closure could take the
                            // wrong arguments: an error, not a guess.
                            let rest = remaining_lists(lists.as_deref(), args.len(), arity)
                                .ok_or_else(|| unsupported_expression(t))?;
                            self.lower_partial_call(&parts, &ends, args, &rest, env, scope, se0)?
                        }
                        _ => self.lower_path_call_with_using(
                            &parts,
                            &ends,
                            args,
                            has_explicit_using,
                            env,
                            se0,
                        )?,
                    });
                } else if let Some(se0_sr) = se0.child_rule("SimpleRef")
                    && tails.len() == 1
                    && let Some(id_n) = se0_sr.child_rule("Id")
                {
                    let raw = node_id_text(id_n);
                    cur = Some(self.lower_path_call_with_using(
                        &[raw],
                        &[],
                        args,
                        has_explicit_using,
                        env,
                        se0,
                    )?);
                } else {
                    let callee = cur.take().ok_or("call missing callee")?;
                    let found = self.overload_at(end);
                    let outer = std::mem::replace(&mut self.call_overload, found);
                    let called = self.call_value(callee, args, t);
                    self.call_overload = outer;
                    cur = Some(called?);
                }
                i += 1;
                continue;
            }

            // Types are not values, and `f _` is the function `f`.
            if t.child_rule("ExprTypeArgs").is_some()
                || t.has_token("_") && base_name_parts.is_some() && i + 1 == tails.len()
            {
                i += 1;
                continue;
            }
            return self.reject_expr(t);
        }

        if let Some(parts) = base_name_parts {
            return self.lower_name_value(&parts, &ends, env, se0);
        }

        match cur {
            Some(value) => Ok(value),
            None => self.reject_expr(se0),
        }
    }

    fn lower_simple_expr0(
        &mut self,
        se0: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some((pv, cs, ty)) = self
            .placeholders
            .get(&(se0.span.start.offset, se0.span.end.offset))
            .cloned()
        {
            return Ok(TypedExpr {
                expr: var(pv),
                is_float: false,
                is_array: false,
                is_str: false,
                is_fn: false,
                class_sym: cs,
                ty,
                full: Ty::Undetermined,
            });
        }
        if let Some(nb) = se0.child_rule("NewBody") {
            if nb.child_rule("TemplateBody").is_some() {
                return self.lower_anon_new_body(nb, env, scope);
            }
            if let Some(ca) = nb.child_rule("ConstrApp") {
                // `new A with B`, and a second list of arguments.
                if nb.child_rules("ConstrApp").len() > 1
                    || ca.child_rules("ParArgumentExprs").len() > 1
                {
                    return self.reject_expr(nb);
                }
                let st1 = ca.child_rule("SimpleType1");
                let ty_txt = st1.map(|n| n.collect_text()).unwrap_or_default();
                let mut trailing_props: Vec<String> = Vec::new();
                if let Some(st1_n) = st1 {
                    let mut seen_type_args = false;
                    for st_tail in st1_n.child_rules("SimpleTypeTail") {
                        if st_tail.child_rule("TypeArgs").is_some() {
                            seen_type_args = true;
                        } else if seen_type_args
                            && st_tail.has_token(".")
                            && let Some(id_n) = st_tail.child_rule("Id")
                        {
                            trailing_props.push(node_id_text(id_n));
                        }
                    }
                }
                let args = if let Some(pa) = ca.child_rule("ParArgumentExprs") {
                    self.extract_parens_exprs(pa, env, scope)?
                } else {
                    Vec::new()
                };
                if ty_txt
                    .split('[')
                    .next()
                    .is_some_and(|t| t.trim() == "Array")
                {
                    let mut args = args.into_iter();
                    let (Some(len), None) = (args.next(), args.next()) else {
                        return self.reject_expr(nb);
                    };
                    let len = len.expr;
                    let written = ty_txt.trim().starts_with("Array[").then(|| {
                        crate::typeck::parse_type_text(&ty_txt, &self.current_type_params)
                    });
                    let elem = match &written {
                        Some(Ty::App(_, elem)) => (**elem).clone(),
                        _ => Ty::Undetermined,
                    };
                    let mut arr = TypedExpr::array(self.lower_array_new(len, &elem));
                    if let Some(ty) = written {
                        arr.ty = ty;
                    }
                    return Ok(arr);
                }
                let ty_parts: Vec<String> = ty_txt
                    .split('[')
                    .next()
                    .unwrap_or_default()
                    .split('.')
                    .map(|p| p.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
                let value_target = self.resolve_value_new_target(&ty_parts, env, nb, ca)?;
                let resolved_cls = if let Some((csym, outer_expr)) = value_target {
                    Some((csym, Some(outer_expr)))
                } else {
                    self.resolve_class_by_parts(&ty_parts)
                        .or_else(|| self.library_exception(&ty_parts))
                        .or_else(|| self.resolve_baos(&ty_parts))
                        .map(|csym| (csym, None))
                };
                if let Some((csym, explicit_outer)) = resolved_cls
                    && let Some(meta) = self.class_metas.get(&csym).cloned()
                    && (meta.emits_class_runtime() || !meta.auxiliary.is_empty())
                {
                    let outer_arg = if matches!(meta.kind, ClassKind::Class | ClassKind::Trait)
                        && let Some(ref req_outer) = meta.outer_class
                    {
                        let oe = explicit_outer
                            .or_else(|| self.resolve_enclosing_instance(req_outer, env))
                            .ok_or_else(|| {
                                format!(
                                    "{}:{}: missing enclosing instance of `{req_outer}` for `{csym}`",
                                    ca.span.start.line, ca.span.start.column
                                )
                            })?;
                        Some(oe)
                    } else {
                        None
                    };
                    let mut args = args;
                    if csym == unmatched::MATCH_ERROR {
                        let (Some(value), true) = (args.pop(), args.is_empty()) else {
                            return self.reject_expr(nb);
                        };
                        return Ok(self.made_match_error(value, ca, scope));
                    }
                    if csym == BAOS {
                        if args.is_empty() {
                            args.push(TypedExpr::scalar(int(32)));
                        } else if args.len() > 1 {
                            return self.reject_expr(nb);
                        }
                    }
                    if csym == ATOMIC_LONG {
                        if args.is_empty() {
                            args.push(TypedExpr::scalar(int(0))); // default: Java AtomicLong() no-arg constructor initializes value to 0L
                        } else if args.len() > 1 {
                            return self.reject_expr(nb);
                        }
                    }
                    if self.is_library_exception(&csym) {
                        if args.is_empty() {
                            args.push(default_message(&csym));
                        } else if args.len() > 1 || args[0].class_sym.is_some() {
                            // The cause.
                            return self.reject_expr(nb);
                        }
                    }
                    let made = if meta.auxiliary.is_empty() {
                        let (prelude, call_args) = self.fill_ctor_defaults(
                            &meta,
                            outer_arg,
                            args.into_iter().map(|a| a.expr).collect(),
                        );
                        let expected_len = meta.ctor_params.len()
                            + usize::from(
                                meta.outer_class.is_some()
                                    && matches!(meta.kind, ClassKind::Class | ClassKind::Trait),
                            );
                        if call_args.len() != expected_len {
                            return self.reject_expr(ca);
                        }
                        let inst = self.make_instance(&csym, nb, call_args);
                        prelude
                            .into_iter()
                            .rev()
                            .fold(inst, |acc, (v, e)| let_in(v, e, acc))
                    } else {
                        let list = ca.child_rule("ParArgumentExprs");
                        self.call_constructor(
                            &meta,
                            meta.auxiliary.len(),
                            outer_arg,
                            args,
                            nb,
                            list,
                        )?
                    };
                    let mut inst = TypedExpr::inst(made, csym);
                    for prop in trailing_props {
                        inst = self.lower_property(inst, &prop, nb)?;
                    }
                    return Ok(inst);
                }
                if let Some((cname, tag, _)) = self.resolve_ctor(&ty_parts, ca)? {
                    return Ok(TypedExpr::inst(
                        self.construct(&cname, tag, args.into_iter().map(|a| a.expr).collect()),
                        cname,
                    ));
                }
                if matches!(ty_parts.join(".").as_str(), "String" | "java.lang.String") {
                    if args.is_empty() {
                        return Ok(TypedExpr::text(str_lit("")));
                    }
                    if args.len() == 1 {
                        let arg = args.into_iter().next().unwrap();
                        if arg.is_text() {
                            return Ok(TypedExpr::text(arg.expr));
                        }
                        let module = ModulePath::from_dotted("scala.runtime.StringOrder");
                        let s = app(qualified_symbol(&module, "fromChars"), vec![arg.expr]);
                        return Ok(TypedExpr::text(s));
                    }
                    return self.reject_expr(nb);
                }
                if matches!(
                    ty_parts.join(".").as_str(),
                    "StringBuilder"
                        | "java.lang.StringBuilder"
                        | "scala.collection.mutable.StringBuilder"
                ) {
                    let init_s = args
                        .into_iter()
                        .next()
                        .map(|a| a.expr)
                        .unwrap_or_else(|| str_lit(""));
                    return Ok(TypedExpr::scalar(prim(PrimOp::RefNew, vec![init_s]))
                        .with_ty(Ty::Con("StringBuilder".to_owned())));
                }
                if let Some(err) = self.classify_stdlib_or_macro_err(&ty_parts, ca) {
                    return Err(err);
                }
                let err = format!(
                    "{}:{}: unsupported class `{}`",
                    ca.span.start.line,
                    ca.span.start.column,
                    ty_parts.join(".")
                );
                return Ok(TypedExpr::scalar(self.stop(&err)));
            }
            return self.reject_expr(nb);
        }

        if let Some(q) = se0.child_rule("Quoted") {
            return Err(unsupported_macro(q, "Quoted"));
        }

        if let Some(es) = se0.child_rule("ExprSplice") {
            return Err(unsupported_macro(es, "ExprSplice"));
        }

        if let Some(be) = se0.child_rule("BlockExpr") {
            return self.lower_block_expr(be, env, scope);
        }

        if let Some(lit) = se0.child_rule("Literal") {
            if lit.child_rule("QuoteId").is_some() {
                return self.reject_expr(lit);
            }
            if let Some(ip) = lit.child_rule("InterpolatedString") {
                return self.lower_interpolated_string(ip, env, scope);
            }
            return lower_literal(lit);
        }

        if has_symbol(se0, "(") {
            if let Some(eip) = se0.child_rule("ExprsInParens") {
                return self.lower_exprs_in_parens_value(eip, env, scope);
            }
            return Ok(TypedExpr::scalar(unit())); // default: `()`
        }

        if let Some(sr) = se0.child_rule("SimpleRef") {
            if let Some(class) = qualified_this(sr) {
                // `C.this`: the instance whose method runs, or one around it.
                let Some(b) = env.get(&this_of(&class)) else {
                    return Err(unsupported_expression(sr));
                };
                let mut this = self.eval_binding(b);
                if this.class_sym.is_none() {
                    this.class_sym = this
                        .ty
                        .head_con()
                        .filter(|c| self.class_metas.contains_key(*c))
                        .map(str::to_owned)
                        .or_else(|| self.resolve_class_by_parts(&[class]));
                }
                return Ok(this);
            }
            if has_kw(sr, "this") {
                if let Some(ref this_v) = self.current_this {
                    return Ok(TypedExpr {
                        expr: var(this_v),
                        is_float: false,
                        is_array: false,
                        is_str: false,
                        is_fn: false,
                        class_sym: self.current_class.clone(),
                        ty: self
                            .var_tys
                            .get(this_v)
                            .cloned()
                            .unwrap_or(Ty::Undetermined),
                        full: Ty::Undetermined,
                    });
                }
                return self.reject_expr(sr);
            }
            if has_kw(sr, "super") {
                if let Some(id_n) = sr.child_rules("Id").into_iter().last()
                    && let Some(ref cur_cls) = self.current_class.clone()
                    && let Some(ref this_v) = self.current_this.clone()
                {
                    let member = node_id_text(id_n);
                    let call = vt_call(
                        var(this_v),
                        vt_key_super(cur_cls, &member),
                        Vec::new(),
                        Vec::new(),
                        &mut self.fresh,
                    );
                    return Ok(self.with_known_ty(call, self.super_member_type(cur_cls, &member)));
                }
                return self.reject_expr(sr);
            }
            if let Some(id) = sr.child_rule("Id").map(node_id_text) {
                if id == "Nil" {
                    return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new()))
                        .with_ty(Ty::app(Ty::Con("List".to_owned()), Ty::Undetermined)));
                }
                if id == "None" {
                    return Ok(TypedExpr::scalar(make_con(TAG_NONE, "None", Vec::new()))
                        .with_ty(Ty::app(Ty::Con("Option".to_owned()), Ty::Undetermined)));
                }
                return self.lower_name_value(&[id], &[], env, se0);
            }
        }

        self.reject_expr(se0)
    }

    fn lower_interpolated_string(
        &mut self,
        ip: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut kind_name = String::new();
        let mut content_nodes: Vec<&CstNode> = Vec::new();
        for ch in &ip.children {
            if ch.kind == "AlphaId" && kind_name.is_empty() {
                kind_name = ch.collect_text().trim().to_owned();
            } else {
                content_nodes.push(ch);
            }
        }
        if !matches!(kind_name.as_str(), "s" | "f" | "raw") {
            // An interpolator of the user is a method of `StringContext`.
            return self.reject_expr(ip);
        }
        let is_raw = kind_name == "raw";
        let full_raw: String = content_nodes.iter().map(|n| n.collect_text()).collect();
        let quote_delim = if full_raw.starts_with("\"\"\"") {
            "\"\"\""
        } else {
            "\""
        };
        let last_tok_idx = content_nodes.iter().rposition(|n| n.is_token);
        let mut stripped_open = false;
        let mut pieces: Vec<Piece<'_>> = Vec::new();

        for (idx, ch) in content_nodes.iter().enumerate() {
            if ch.kind == "IpEscape" {
                if let Some(bb) = ch.child_rule("BraceBlock") {
                    let te = if let Some(blk) = bb
                        .child_rule("BraceStats")
                        .and_then(|bs| bs.child_rule("Block"))
                    {
                        self.lower_block(blk, env, scope)?
                    } else {
                        return self.reject_expr(ch);
                    };
                    pieces.push(Piece::Value(Box::new(te), ch));
                } else {
                    let t = ch.collect_text();
                    if t == "$$" {
                        add_text(&mut pieces, "$", ch);
                    } else if t == "$\"" {
                        add_text(&mut pieces, "\"", ch);
                    } else if let Some(ident) = t.trim().strip_prefix('$') {
                        let te = self.lower_name_value(&[ident.to_owned()], &[], env, ch)?;
                        let te = self.typed_node(ch, te);
                        pieces.push(Piece::Value(Box::new(te), ch));
                    } else {
                        return self.reject_expr(ch);
                    }
                }
            } else if ch.is_token {
                let mut seg = ch.text.as_str();
                if !stripped_open && seg.starts_with(quote_delim) {
                    seg = &seg[quote_delim.len()..];
                    stripped_open = true;
                }
                if Some(idx) == last_tok_idx && seg.ends_with(quote_delim) {
                    seg = &seg[..seg.len() - quote_delim.len()];
                }
                if !seg.is_empty() {
                    let txt = if is_raw {
                        seg.to_owned()
                    } else {
                        escape::scala(seg)
                            .and_then(escape::text)
                            .map_err(|e| escape::at(ch, &e))?
                    };
                    add_text(&mut pieces, &txt, ch);
                }
            }
        }

        let parts = if kind_name == "f" {
            self.formatted(pieces)?
        } else {
            (pieces.into_iter())
                .map(|piece| match piece {
                    Piece::Text(text, _) => str_lit(text),
                    Piece::Value(value, _) => self.text(*value),
                })
                .collect()
        };
        let mut iter = parts.into_iter();
        let combined = match iter.next() {
            Some(first) => iter.fold(first, |acc, p| prim(PrimOp::Append, vec![acc, p])),
            None => str_lit(""),
        };
        Ok(TypedExpr::text(combined))
    }

    fn eval_binding(&mut self, b: &Binding) -> TypedExpr {
        match b {
            Binding::Val {
                var: v,
                is_float,
                is_array,
            } => TypedExpr {
                expr: if self.by_name_vars.contains(v) {
                    call_closure(var(v), vec![unit()]) // default: a by-name argument takes no value
                } else {
                    var(v)
                },
                is_float: *is_float,
                is_array: *is_array,
                is_str: false,
                is_fn: false,
                class_sym: self.var_classes.get(v).cloned(),
                ty: self.var_tys.get(v).cloned().unwrap_or_else(|| {
                    if *is_float {
                        Ty::Con("Double".to_owned())
                    } else if *is_array {
                        Ty::Con("Array".to_owned())
                    } else {
                        Ty::Undetermined
                    }
                }),
                full: Ty::Undetermined,
            },
            Binding::MutCell {
                cell,
                is_float,
                is_array,
            } => TypedExpr {
                expr: prim(PrimOp::RefGet, vec![var(cell)]),
                is_float: *is_float,
                is_array: *is_array,
                is_str: false,
                is_fn: false,
                class_sym: self.var_classes.get(cell).cloned(),
                ty: self.var_tys.get(cell).cloned().unwrap_or(Ty::Undetermined),
                full: Ty::Undetermined,
            },
            Binding::LazyVal {
                cell,
                init_clo,
                is_float,
                is_array,
            } => {
                let vname = self.fresh.fresh("_lv");
                let e = case_expr(
                    prim(PrimOp::RefGet, vec![var(cell)]),
                    vec![
                        FrontendAlt {
                            tag: TAG_SOME,
                            ctor_name: "Some".to_owned(),
                            bindings: vec![vname.clone()],
                            body: var(&vname),
                        },
                        FrontendAlt {
                            tag: TAG_NONE,
                            ctor_name: "None".to_owned(),
                            bindings: Vec::new(),
                            body: let_in(
                                &vname,
                                call_closure(var(init_clo), vec![unit()]), // default: an unused argument
                                let_in(
                                    "_ls",
                                    prim(
                                        PrimOp::RefSet,
                                        vec![
                                            var(cell),
                                            make_con(TAG_SOME, "Some", vec![var(&vname)]),
                                        ],
                                    ),
                                    var(&vname),
                                ),
                            ),
                        },
                    ],
                    None,
                );
                TypedExpr {
                    expr: e,
                    is_float: *is_float,
                    is_array: *is_array,
                    is_str: false,
                    is_fn: false,
                    class_sym: None,
                    ty: self.var_tys.get(cell).cloned().unwrap_or(Ty::Undetermined),
                    full: Ty::Undetermined,
                }
            }
            Binding::InstanceField {
                owner_sym,
                name,
                is_float,
                is_array,
                is_str,
                outer_depth,
                ..
            } => {
                // The `_cap_mut_` prefix also starts with `_cap_`, so it goes first.
                let owner = owner_sym
                    .strip_prefix("_cap_mut_")
                    .or_else(|| owner_sym.strip_prefix("_cap_"))
                    .unwrap_or(owner_sym);
                let key = vt_key_field_get(owner, name);
                let expr = if let Some((recv_expr, _)) = self.outer_receiver(*outer_depth) {
                    let raw_get = vt_call(recv_expr, key, Vec::new(), Vec::new(), &mut self.fresh);
                    if owner_sym.starts_with("_cap_mut_") {
                        prim(PrimOp::RefGet, vec![raw_get])
                    } else {
                        raw_get
                    }
                } else {
                    unit() // default: a field is bound only where there is a `this`
                };
                let ty = self
                    .var_tys
                    .get(&captured_ty_key(owner, name))
                    .cloned()
                    .or_else(|| self.library_ty(self.field_type(owner, name)?));
                TypedExpr {
                    expr,
                    is_float: *is_float,
                    is_array: *is_array,
                    is_str: *is_str,
                    is_fn: false,
                    class_sym: None,
                    ty: ty.unwrap_or(Ty::Undetermined),
                    full: Ty::Undetermined,
                }
            }
            Binding::InstanceMethod {
                name,
                ret_float,
                outer_depth,
            } => {
                let (expr, recv_cls) =
                    if let Some((recv_expr, cls)) = self.outer_receiver(*outer_depth) {
                        (
                            vt_call(
                                recv_expr,
                                vt_key_method(name),
                                Vec::new(),
                                Vec::new(),
                                &mut self.fresh,
                            ),
                            Some(cls),
                        )
                    } else {
                        (unit(), None) // default: a method is bound only where there is a `this`
                    };
                let ty = recv_cls
                    .as_deref()
                    .and_then(|c| self.library_ty(self.method_result(c, name)))
                    .unwrap_or(Ty::Undetermined);
                TypedExpr {
                    expr,
                    is_float: *ret_float,
                    is_array: false,
                    is_str: false,
                    is_fn: false,
                    class_sym: None,
                    ty,
                    full: Ty::Undetermined,
                }
            }
            Binding::OuterThis { class_sym, depth } => {
                let expr = self
                    .outer_receiver(*depth)
                    .map(|(e, _)| e)
                    .unwrap_or_else(unit); // default: OuterThis is bound only where there is a `this`
                TypedExpr {
                    expr,
                    is_float: false,
                    is_array: false,
                    is_str: false,
                    is_fn: false,
                    class_sym: Some(class_sym.clone()),
                    ty: Ty::Con(class_sym.clone()),
                    full: Ty::Undetermined,
                }
            }
            Binding::LocalFn {
                sym,
                caps,
                ret_float,
            } => {
                let captures = self.local_arguments(sym, caps);
                let lists = self.local_param_lists.get(sym);
                if lists.is_none_or(|lists| lists.iter().sum::<usize>() == 0) {
                    TypedExpr {
                        expr: app(sym, captures),
                        is_float: *ret_float,
                        is_array: false,
                        is_str: false,
                        is_fn: false,
                        class_sym: None,
                        ty: self.var_tys.get(sym).cloned().unwrap_or(Ty::Undetermined),
                        full: Ty::Undetermined,
                    }
                } else {
                    TypedExpr::func(
                        mimoid_lang_common::ir::closure(sym, captures),
                        Ty::Undetermined,
                    )
                }
            }
        }
    }

    /// A call of a (possibly qualified) name (ADR 0052): locals, then the resolved
    /// definition, then the builtins. A name found nowhere is an error.
    /// The number of parameters of the `def` that `parts` names, with its parameter lists
    /// when this file defines it (ADR 0063). `None` for a local name and for anything but a
    /// `def` with parameters.
    fn callee_shape(
        &self,
        parts: &[String],
        env: &BTreeMap<String, Binding>,
        node: &CstNode,
    ) -> Result<Option<CalleeShape>, String> {
        if let [raw] = parts
            && let Some(b) = env.get(raw)
        {
            return Ok(match b {
                Binding::LocalFn { sym, .. } => self.local_param_lists.get(sym).and_then(|lists| {
                    let arity: usize = lists.iter().sum();
                    (arity > 0).then(|| (arity, Some(lists.clone())))
                }),
                _ => None,
            });
        }
        let found = match parts {
            [raw] => self.resolve_name(raw, any_kind, node)?,
            _ => self
                .resolve_qualified(parts, any_kind)
                .filter(|(_, used)| *used == parts.len())
                .map(|(n, _)| n),
        };
        Ok(found.and_then(|n| match n.kind {
            // `Vector(…)` takes any number of elements.
            _ if n.symbol.strip_prefix(VECTOR) == Some("__new") => None,
            _ if n.symbol.contains(OVERLOAD_SUFFIX) => None,
            NameKind::Function { arity } if arity > 0 => {
                Some((arity, self.param_lists.get(&n.symbol).cloned()))
            }
            _ => None,
        }))
    }

    /// A call of `parts` with the first parameter lists only (ADR 0063): a closure that
    /// takes the next list and returns the closure of the list after it, and so on. The
    /// given arguments are evaluated once, before the closure is made.
    #[allow(clippy::too_many_arguments)]
    fn lower_partial_call(
        &mut self,
        parts: &[String],
        ends: &[usize],
        args: Vec<TypedExpr>,
        rest: &[usize],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        let mut inner_scope = scope.clone();
        let mut lets = Vec::with_capacity(args.len());
        let mut call_args = Vec::new();
        for a in args {
            let v = self.fresh.fresh("_pa");
            inner_scope.insert(v.clone());
            call_args.push(TypedExpr { expr: var(&v), ..a });
            lets.push((v, a.expr));
        }
        let mut list_params = Vec::with_capacity(rest.len());
        let mut scopes = Vec::with_capacity(rest.len());
        for &size in rest {
            scopes.push(inner_scope.clone());
            let ps: Vec<String> = (0..size).map(|_| self.fresh.fresh("_pp")).collect();
            inner_scope.extend(ps.iter().cloned());
            call_args.extend(ps.iter().map(|p| TypedExpr::scalar(var(p))));
            list_params.push(ps);
        }
        let call = self.lower_path_call_with_using(parts, ends, call_args, false, env, node)?;
        let mut body = call.expr;
        for (ps, sc) in list_params.into_iter().zip(scopes).rev() {
            body = self.lift_closure(ps, body, &sc);
        }
        Ok(TypedExpr::scalar(
            lets.into_iter()
                .rev()
                .fold(body, |acc, (v, e)| let_in(v, e, acc)),
        ))
    }

    fn expected_param_tys_for_parts(&self, parts: &[String], node: &CstNode) -> Vec<Ty> {
        let found = match parts {
            [raw] => self.resolve_name(raw, any_kind, node).ok().flatten(),
            _ => self
                .resolve_qualified(parts, any_kind)
                .filter(|(_, used)| *used == parts.len())
                .map(|(n, _)| n),
        };
        if let Some(n) = found
            && !n.symbol.contains(OVERLOAD_SUFFIX)
            && let Some(sig) = self.def_sigs.get(&n.symbol)
        {
            return sig.explicit_params.clone();
        }
        Vec::new()
    }

    /// `callee(args)` for a value: an element of an array, a character of a string, `apply` of
    /// a class, or the call of a function.
    fn call_value(
        &mut self,
        callee: TypedExpr,
        args: Vec<TypedExpr>,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        if callee.is_array && args.len() == 1 {
            let elem = match &callee.ty {
                Ty::App(_, t) => (**t).clone(),
                _ => Ty::Undetermined,
            };
            let read = self.array_get(callee.expr, args[0].expr.clone());
            return Ok(self.with_known_ty(read, elem));
        }
        if callee.is_text() && args.len() == 1 {
            return self.lower_method_call(callee, "charAt", args, node);
        }
        let has_apply = callee.class_sym.as_ref().is_some_and(|c| {
            linearized_ancestors(c, &self.class_metas)
                .iter()
                .filter_map(|s| self.class_metas.get(s))
                .any(|m| m.methods.iter().any(|d| d.name == "apply"))
        });
        if has_apply {
            return self.lower_method_call(callee, "apply", args, node);
        }
        if is_not_scalar(&callee)
            && !callee.is_fn
            && self.has_extension(&callee, "apply", args.len())
        {
            return self.lower_method_call(callee, "apply", args, node);
        }
        if is_not_scalar(&callee) && !callee.is_fn {
            // `xs(i)` is `xs.apply(i)`: this value is no function.
            return self.unknown_member(&callee, "apply", node);
        }
        let args = args.into_iter().map(|a| a.expr).collect();
        Ok(TypedExpr::scalar(call_function(callee.expr, args)))
    }

    pub(crate) fn is_non_case_class_ctor(&self, n: &ExportedName) -> bool {
        let cls_sym = n.symbol.strip_suffix("__new").unwrap_or(&n.symbol);
        (matches!(n.kind, NameKind::Constructor { .. }) || n.symbol.ends_with("__new"))
            && self
                .class_metas
                .get(cls_sym)
                .is_some_and(|cm| cm.kind != ClassKind::CaseClass)
    }

    pub(crate) fn overload_base(symbol: &str) -> &str {
        symbol
            .split_once(OVERLOAD_SUFFIX)
            .map(|(b, _)| b)
            .or_else(|| symbol.strip_suffix("__new"))
            .unwrap_or(symbol)
    }

    fn overload_param_types(&self, candidate: &ExportedName) -> Option<Vec<Ty>> {
        if let Some(sig) = self.def_sigs.get(&candidate.symbol) {
            return Some(sig.explicit_params.clone());
        }
        if matches!(candidate.kind, NameKind::Constructor { .. })
            || candidate.symbol.ends_with("__new")
        {
            let cls_sym = candidate
                .symbol
                .strip_suffix("__new")
                .unwrap_or(&candidate.symbol);
            if let Some(meta) = self.class_metas.get(cls_sym) {
                let tparams: BTreeSet<String> = self
                    .env
                    .inference
                    .classes
                    .get(cls_sym)
                    .map(|(ps, _)| ps.iter().cloned().collect())
                    .unwrap_or_default();
                return Some(
                    meta.ctor_params
                        .iter()
                        .map(|p| {
                            let ty = crate::typeck::parse_type_text(&p.ty, &tparams);
                            if matches!(ty, Ty::Var(_)) {
                                Ty::Undetermined
                            } else {
                                ty
                            }
                        })
                        .collect(),
                );
            }
        }
        None
    }

    fn select_module_overload(
        &self,
        first: &ExportedName,
        args: &[TypedExpr],
        found: Option<Overload>,
        node: &CstNode,
    ) -> Result<Option<ExportedName>, String> {
        let base = Self::overload_base(&first.symbol);
        let candidates: Vec<&ExportedName> = self
            .env
            .modules
            .iter()
            .flat_map(|(path, entry)| {
                let visible =
                    self.scopes.iter().any(|s| &s.path == path) || self.can_access_private(path);
                entry.names.iter().filter(move |candidate| {
                    candidate.name.starts_with(OVERLOAD_EXPORT)
                        && (candidate.public || visible)
                        && Self::overload_base(&candidate.symbol) == base
                })
            })
            .collect();
        if candidates.is_empty() && !first.symbol.contains(OVERLOAD_SUFFIX) {
            return Ok(None);
        }
        let named = |selected: &ExportedName| {
            Some(ExportedName {
                name: first.name.clone(),
                ..selected.clone()
            })
        };
        if let Some(Overload::Chosen(suffix)) = &found {
            let symbol = if suffix.is_empty() {
                base.to_owned()
            } else {
                module_overload_symbol(base, suffix)
            };
            if let Some(selected) = candidates.iter().copied().find(|c| {
                c.symbol == symbol || (suffix.is_empty() && c.symbol == format!("{base}__new"))
            }) {
                return Ok(named(selected));
            }
        } else {
            found_overload(
                found,
                std::iter::empty::<()>(),
                |()| String::new(),
                &first.name,
                node,
            )?;
        }
        let types = args.iter().map(overload_argument_type).collect::<Vec<_>>();
        let mut matching = candidates.into_iter().filter(|candidate| {
            self.overload_param_types(candidate).is_some_and(|params| {
                params.len() == types.len()
                    && params.iter().zip(&types).all(|(param, actual)| {
                        param == actual || *param == Ty::Undetermined || *actual == Ty::Undetermined
                    })
            })
        });
        let span = node.span.start;
        let name = &first.name;
        let Some(selected) = matching.next() else {
            return Err(format!(
                "{}:{}: no overload of `{name}`",
                span.line, span.column
            ));
        };
        if matching.next().is_some() {
            return Err(format!(
                "{}:{}: ambiguous name `{name}`",
                span.line, span.column
            ));
        }
        Ok(named(selected))
    }

    /// The call of `n`, or of the value of `n` if `n` takes no arguments itself.
    fn call_resolved(
        &mut self,
        n: &ExportedName,
        parts: &[String],
        ends: &[usize],
        args: Vec<TypedExpr>,
        has_explicit_using: bool,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        let found = self.call_overload.take();
        let selected = self.select_module_overload(n, &args, found, node)?;
        let n = selected.as_ref().unwrap_or(n);
        if n.symbol == format!("{BIG_INT}__new")
            && let [_] = &args[..]
            && let Some(arg) = args.first()
        {
            return Ok(self.big_int(arg.clone()));
        }
        if n.symbol == format!("{VECTOR}__new") {
            let items = args.into_iter().map(|a| a.expr).collect();
            return Ok(TypedExpr::inst(vector(list_of(items)), VECTOR));
        }
        let is_val = self.val_metas.contains_key(&n.symbol);
        let is_value = matches!(n.kind, NameKind::Value | NameKind::Function { arity: 0 })
            && !has_explicit_using
            && (is_val || !args.is_empty())
            && (self.def_sigs.get(&n.symbol)).is_none_or(|s| s.implicit_params.is_empty());
        if !is_value {
            return self.apply_resolved_checked(n, args, has_explicit_using, Some(node));
        }
        let callee = self.value_of_resolved_checked(n, node)?;
        let callee = self.typed_part(node, ends, parts.len(), callee);
        self.call_value(callee, args, node)
    }

    fn lower_path_call_with_using(
        &mut self,
        parts: &[String],
        ends: &[usize],
        args: Vec<TypedExpr>,
        has_explicit_using: bool,
        env: &BTreeMap<String, Binding>,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        let name = parts.last().ok_or("call missing callee")?;
        self.called(name_end(node, ends, parts.len()), name, |ctx| {
            ctx.lower_named_call(parts, ends, args, has_explicit_using, env, node)
        })
    }

    fn lower_named_call(
        &mut self,
        parts: &[String],
        ends: &[usize],
        args: Vec<TypedExpr>,
        has_explicit_using: bool,
        env: &BTreeMap<String, Binding>,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        if let [raw] = parts {
            if let Some(
                b @ (Binding::Val { .. }
                | Binding::MutCell { .. }
                | Binding::LazyVal { .. }
                | Binding::InstanceField { .. }),
            ) = env.get(raw)
            {
                let mut callee = self.eval_binding(b);
                if let Binding::InstanceField {
                    owner_sym, name, ..
                } = b
                    && let Some(ty) = self.field_type(owner_sym, name)
                {
                    let typed = self.with_field_ty(callee.expr.clone(), ty);
                    if typed.class_sym.is_some() || typed.is_array || typed.is_str {
                        callee = typed;
                    }
                }
                return self.call_value(callee, args, node);
            }
            if let Some(Binding::InstanceMethod {
                name,
                ret_float,
                outer_depth,
            }) = env.get(raw)
                && let Some((recv_expr, class)) = self.outer_receiver(*outer_depth)
            {
                let receiver = TypedExpr::inst(recv_expr.clone(), class.clone());
                if let Some(overload) = self.overloaded_method(&receiver, name, &args, node)? {
                    return Ok(overload);
                }
                let (key, mut all) = self.method_key(Some(&class), name);
                all.extend(args.into_iter().map(|a| a.expr));
                let call = vt_call(recv_expr, key, all, Vec::new(), &mut self.fresh);
                let ty = self
                    .library_ty(self.method_result(&class, name))
                    .unwrap_or(Ty::Undetermined);
                return Ok(TypedExpr {
                    expr: call,
                    is_float: *ret_float,
                    is_array: false,
                    is_str: false,
                    is_fn: false,
                    class_sym: None,
                    ty,
                    full: Ty::Undetermined,
                });
            }
            if let Some(Binding::LocalFn {
                sym,
                caps,
                ret_float,
            }) = env.get(raw)
            {
                let mut call_args = self.local_arguments(sym, caps);
                call_args.extend(args.into_iter().map(|a| a.expr));
                return Ok(TypedExpr {
                    expr: app(sym, call_args),
                    is_float: *ret_float,
                    is_array: false,
                    is_str: false,
                    is_fn: false,
                    class_sym: None,
                    ty: self.var_tys.get(sym).cloned().unwrap_or(Ty::Undetermined),
                    full: Ty::Undetermined,
                });
            }
            if let Some(n) = self.resolve_name(raw, any_kind, node)? {
                if self.is_non_case_class_ctor(&n)
                    && let Some(m) = self.resolve_module_ref(parts)
                    && let Some(apply) =
                        self.find_in(&m, "apply", !self.can_access_private(&m), any_kind)
                {
                    return self.call_resolved(&apply, parts, ends, args, has_explicit_using, node);
                }
                return self.call_resolved(&n, parts, ends, args, has_explicit_using, node);
            }
            if let Some(m) = self.resolve_module_ref(parts) {
                if let Some(te) = self.try_lower_collection_ctor(&m.0.join("."), &args) {
                    return Ok(te);
                }
                let private_ok = self.can_access_private(&m);
                if let Some(apply) = self.find_in(&m, "apply", !private_ok, any_kind) {
                    return self.call_resolved(&apply, parts, ends, args, has_explicit_using, node);
                }
            }
            if let Some(csym) = self.resolve_class_by_parts(parts)
                && let Some(te) = self.try_lower_collection_ctor_sym(&csym, &args)
            {
                return Ok(te);
            }
        } else if let Some((n, used)) = self.resolve_qualified(parts, any_kind) {
            if used == parts.len() {
                if self.is_non_case_class_ctor(&n)
                    && let Some(m) = self.resolve_module_ref(parts)
                    && let Some(apply) =
                        self.find_in(&m, "apply", !self.can_access_private(&m), any_kind)
                {
                    return self.call_resolved(&apply, parts, ends, args, has_explicit_using, node);
                }
                return self.call_resolved(&n, parts, ends, args, has_explicit_using, node);
            }
            // `M.v.p.m(args)`: member accesses on the value of `M.v`, then a method call.
            let mut recv = self.called(name_end(node, ends, used), &parts[used - 1], |ctx| {
                ctx.value_of_resolved_checked(&n, node)
            })?;
            for (i, p) in parts.iter().enumerate().skip(used) {
                recv = self.typed_part(node, ends, i, recv);
                if i + 1 < parts.len() {
                    let end = name_end(node, ends, i + 1);
                    recv = self.called(end, p, |ctx| ctx.lower_property(recv, p, node))?;
                }
            }
            return self.lower_method_call(recv, &parts[parts.len() - 1], args, node);
        } else {
            if let Some(m) = self.resolve_module_ref(parts) {
                if let Some(te) = self.try_lower_collection_ctor(&m.0.join("."), &args) {
                    return Ok(te);
                }
                let private_ok = self.can_access_private(&m);
                if let Some(apply) = self.find_in(&m, "apply", !private_ok, any_kind) {
                    return self.call_resolved(&apply, parts, ends, args, has_explicit_using, node);
                }
            }
            if let Some(csym) = self.resolve_class_by_parts(parts)
                && let Some(te) = self.try_lower_collection_ctor_sym(&csym, &args)
            {
                return Ok(te);
            }
            // Check `Object.inheritedMethod(args)` for `object O extends T`
            for k in (1..parts.len()).rev() {
                if let Some(m) = self.resolve_module_ref(&parts[..k]) {
                    let obj_sym = qualified_symbol(&m, "");
                    let obj_sym = obj_sym.strip_suffix("__").unwrap_or(&obj_sym).to_owned();
                    if self
                        .class_metas
                        .get(&obj_meta_key(&obj_sym))
                        .is_some_and(|cm| {
                            cm.kind == ClassKind::Object && !cm.parent_refs.is_empty()
                        })
                    {
                        let mut recv = TypedExpr::inst(
                            app(format!("{obj_sym}{OBJ_INST_SUFFIX}"), Vec::new()),
                            obj_meta_key(&obj_sym),
                        );
                        for (i, p) in parts.iter().enumerate().skip(k) {
                            recv = self.typed_part(node, ends, i, recv);
                            if i + 1 < parts.len() {
                                let end = name_end(node, ends, i + 1);
                                recv =
                                    self.called(end, p, |ctx| ctx.lower_property(recv, p, node))?;
                            }
                        }
                        return self.lower_method_call(recv, &parts[parts.len() - 1], args, node);
                    }
                }
            }
        }
        let joined = parts.join(".");
        if matches!(
            joined.as_str(),
            "System.arraycopy" | "java.lang.System.arraycopy"
        ) {
            return self.array_copy(node, args);
        }
        if matches!(
            joined.as_str(),
            "Pattern.compile" | "java.util.regex.Pattern.compile"
        ) {
            return self.compile_pattern(node, &args);
        }
        let cands = self.expand_stdlib_candidates(parts);
        if cands.len() == 1 {
            if let Some(te) = self.lower_builtin_call(&joined, args) {
                return Ok(te);
            }
        } else {
            for cand in &cands {
                let dj = cand.join(".");
                if matches!(
                    dj.as_str(),
                    "Pattern.compile" | "java.util.regex.Pattern.compile"
                ) {
                    return self.compile_pattern(node, &args);
                }
                if let Some(te) = self.lower_builtin_call(&dj, args.clone()) {
                    return Ok(te);
                }
            }
        }
        if let Some(err) = self.classify_stdlib_or_macro_err(parts, node) {
            return Err(err);
        }
        Err(unresolved_at(node, &joined))
    }

    /// Lower vararg calls to stdlib `Map`/`Set`/`LazyList` factories with runtime type tags.
    fn lower_random_method(
        &mut self,
        recv: TypedExpr,
        method: &str,
        args: Vec<TypedExpr>,
    ) -> Option<TypedExpr> {
        match (method, args.as_slice()) {
            ("nextInt", []) => {
                let out = self.call_direct_member(&format!("{RANDOM}__nextInt"), vec![recv.expr]);
                Some(TypedExpr {
                    ty: Ty::Con("Int".to_owned()),
                    ..out
                })
            }
            ("nextInt", [bound]) => {
                let out = self.call_direct_member(
                    &format!("{RANDOM}__nextIntBounded"),
                    vec![recv.expr, bound.expr.clone()],
                );
                Some(TypedExpr {
                    ty: Ty::Con("Int".to_owned()),
                    ..out
                })
            }
            ("nextLong", []) => {
                let out = self.call_direct_member(&format!("{RANDOM}__nextLong"), vec![recv.expr]);
                Some(TypedExpr {
                    ty: Ty::Con("Long".to_owned()),
                    ..out
                })
            }
            ("nextBoolean", []) => {
                let out =
                    self.call_direct_member(&format!("{RANDOM}__nextBoolean"), vec![recv.expr]);
                Some(TypedExpr::boolean(out.expr))
            }
            ("nextFloat", []) => {
                let out = self.call_direct_member(&format!("{RANDOM}__nextFloat"), vec![recv.expr]);
                Some(TypedExpr::single(out.expr))
            }
            ("nextDouble", []) => {
                let out =
                    self.call_direct_member(&format!("{RANDOM}__nextDouble"), vec![recv.expr]);
                Some(TypedExpr::float(out.expr))
            }
            ("setSeed", [seed]) => Some(self.call_direct_member(
                &format!("{RANDOM}__setSeed"),
                vec![recv.expr, seed.expr.clone()],
            )),
            _ => None,
        }
    }

    fn try_lower_collection_ctor(&mut self, dotted: &str, args: &[TypedExpr]) -> Option<TypedExpr> {
        let sym = match dotted {
            "scala.collection.mutable.Map" => MUT_MAP,
            "scala.collection.immutable.Map" | "scala.collection.Map" => IMMUT_MAP,
            "scala.collection.immutable.Set" | "scala.collection.Set" => IMMUT_SET,
            "scala.collection.immutable.LazyList" => LAZY_LIST,
            _ => return None,
        };
        self.try_lower_collection_ctor_sym(sym, args)
    }

    fn try_lower_collection_ctor_sym(
        &mut self,
        sym: &str,
        args: &[TypedExpr],
    ) -> Option<TypedExpr> {
        let is_map = matches!(sym, MUT_MAP | IMMUT_MAP);
        if !matches!(sym, MUT_MAP | IMMUT_MAP | IMMUT_SET | LAZY_LIST)
            || !self.class_metas.contains_key(sym)
        {
            return None;
        }
        let items: Vec<FrontendExpr> = args.iter().map(|a| a.expr.clone()).collect();
        let from_list = format!("{sym}__fromList");
        let needed = self.needed_types(&from_list).to_vec();
        let made = if needed.is_empty() {
            app(&from_list, vec![list_of(items)])
        } else {
            let (elem_ty, val_ty) = args
                .first()
                .map(|a| match (is_map, &a.ty) {
                    (true, Ty::App(inner, v)) if inner.head_con() == Some("_Tuple2") => {
                        match inner.as_ref() {
                            Ty::App(_, k) => ((**k).clone(), (**v).clone()),
                            _ => (Ty::Undetermined, (**v).clone()),
                        }
                    }
                    _ => (a.ty.clone(), Ty::Undetermined),
                })
                .unwrap_or((Ty::Undetermined, Ty::Undetermined));
            let mut call_args: Vec<FrontendExpr> = needed
                .iter()
                .enumerate()
                .map(|(idx, name)| {
                    if is_map && (name == "V" || idx == 1) {
                        self.type_value(&val_ty)
                    } else {
                        self.type_value(&elem_ty)
                    }
                })
                .collect();
            call_args.push(list_of(items));
            app(format!("{from_list}__1types"), call_args)
        };
        Some(TypedExpr::inst(made, sym))
    }

    /// The builtin functions and constructors the lowering knows by name, or `None`.
    fn lower_builtin_call(&mut self, joined: &str, args: Vec<TypedExpr>) -> Option<TypedExpr> {
        match joined {
            "println"
            | "Console.println"
            | "Console.out.println"
            | "Predef.println"
            | "scala.Console.println"
            | "scala.Console.out.println"
            | "scala.Predef.println" => {
                let arg = args.into_iter().next();
                let arg_e = arg.map_or_else(|| str_lit(""), |a| self.text(a));
                Some(TypedExpr::scalar(rt_println(arg_e, &mut self.fresh)))
            }
            "sys.error" | "scala.sys.error" if args.len() == 1 => {
                let msg = args.into_iter().next()?;
                let class = ["scala", "RuntimeException"].map(str::to_owned);
                let exception = match self.resolve_class_by_parts(&class) {
                    Some(csym) => app(format!("{csym}__new"), vec![msg.expr]),
                    None => msg.expr,
                };
                Some(
                    TypedExpr::scalar(throw_expr(exception)).with_ty(Ty::Con("Nothing".to_owned())),
                )
            }
            "Integer.parseUnsignedInt" | "java.lang.Integer.parseUnsignedInt"
                if args.len() == 1 || args.len() == 2 =>
            {
                let module = ModulePath::from_dotted("scala.runtime.Numbers");
                let (fn_name, call_args) = if args.len() == 1 {
                    ("parseUnsignedInt10", vec![args[0].expr.clone()])
                } else {
                    (
                        "parseUnsignedInt",
                        vec![args[0].expr.clone(), args[1].expr.clone()],
                    )
                };
                Some(
                    TypedExpr::scalar(app(qualified_symbol(&module, fn_name), call_args))
                        .with_ty(Ty::Con("Int".to_owned())),
                )
            }
            "Matcher.quoteReplacement" | "java.util.regex.Matcher.quoteReplacement"
                if args.len() == 1 =>
            {
                let module = ModulePath::from_dotted("scala.runtime.RegexCompat");
                Some(TypedExpr::text(app(
                    qualified_symbol(&module, "quoteReplacement"),
                    vec![args[0].expr.clone()],
                )))
            }
            "Long.rotateLeft" | "java.lang.Long.rotateLeft" if args.len() == 2 => {
                let module = ModulePath::from_dotted("scala.runtime.Numbers");
                Some(
                    TypedExpr::scalar(app(
                        qualified_symbol(&module, "rotateLeftLong"),
                        vec![args[0].expr.clone(), args[1].expr.clone()],
                    ))
                    .with_ty(Ty::Con("Long".to_owned())),
                )
            }
            "ByteBuffer.wrap" | "java.nio.ByteBuffer.wrap" if args.len() == 1 => {
                let made = app(format!("{BYTE_BUFFER}__new"), vec![args[0].expr.clone()]);
                Some(TypedExpr::inst(made, BYTE_BUFFER.to_owned()))
            }
            "Thread.sleep" | "java.lang.Thread.sleep" if args.len() == 1 || args.len() == 2 => {
                let module = ModulePath::from_dotted("scala.runtime.ThreadCompat");
                let (fn_name, call_args) = if args.len() == 1 {
                    ("sleep", vec![args[0].expr.clone()])
                } else {
                    (
                        "sleepNanos",
                        vec![args[0].expr.clone(), args[1].expr.clone()],
                    )
                };
                Some(
                    TypedExpr::scalar(app(qualified_symbol(&module, fn_name), call_args))
                        .with_ty(Ty::Con("Unit".to_owned())),
                )
            }
            "System.currentTimeMillis" | "java.lang.System.currentTimeMillis"
                if args.is_empty() =>
            {
                Some(
                    TypedExpr::scalar(prim(
                        PrimOp::Div,
                        vec![
                            host_call(None, "rt_realtime_now", Vec::new()),
                            int(1_000_000),
                        ],
                    ))
                    .with_ty(Ty::Con("Long".to_owned())),
                )
            }
            "System.nanoTime" | "java.lang.System.nanoTime" if args.is_empty() => Some(
                TypedExpr::scalar(host_call(None, "rt_monotonic_now", Vec::new()))
                    .with_ty(Ty::Con("Long".to_owned())),
            ),
            "Path.of" | "java.nio.file.Path.of" | "Paths.get" | "java.nio.file.Paths.get"
                if !args.is_empty() =>
            {
                let mut it = args.into_iter().map(|a| a.expr);
                let first = it.next()?;
                let joined = it.fold(first, |acc, part| {
                    prim(
                        PrimOp::Append,
                        vec![prim(PrimOp::Append, vec![acc, str_lit("/")]), part],
                    )
                });
                let made = app(format!("{JPATH}__new"), vec![joined]);
                Some(TypedExpr::inst(made, JPATH.to_owned()))
            }
            "Random" | "Random.apply" | "scala.util.Random" | "scala.util.Random.apply"
                if args.len() <= 1 =>
            {
                let (fn_name, call_args) = match args.into_iter().next() {
                    Some(seed) => ("makeSeeded", vec![seed.expr]),
                    None => ("make", Vec::new()),
                };
                Some(TypedExpr::inst(
                    app(format!("{RANDOM}__{fn_name}"), call_args),
                    RANDOM.to_owned(),
                ))
            }
            "Random.nextLong"
            | "scala.util.Random.nextLong"
            | "Random.nextInt"
            | "scala.util.Random.nextInt"
            | "Random.nextBoolean"
            | "scala.util.Random.nextBoolean"
            | "Random.nextFloat"
            | "scala.util.Random.nextFloat"
            | "Random.nextDouble"
            | "scala.util.Random.nextDouble"
            | "Random.setSeed"
            | "scala.util.Random.setSeed" => {
                let method = joined.rsplit('.').next()?;
                let inst = TypedExpr::inst(app(format!("{RANDOM}__default"), Vec::new()), RANDOM);
                self.lower_random_method(inst, method, args)
            }
            "List"
            | "scala.List"
            | "scala.collection.immutable.List"
            | "Seq"
            | "scala.Seq"
            | "scala.collection.Seq"
            | "scala.collection.immutable.Seq" => {
                let elem_ty = args
                    .first()
                    .map(|a| a.ty.clone())
                    .unwrap_or(Ty::Undetermined);
                let list_expr = args
                    .into_iter()
                    .rev()
                    .fold(make_con(TAG_NIL, "Nil", Vec::new()), |acc, item| {
                        make_con(TAG_CONS, "_Cons", vec![item.expr, acc])
                    });
                Some(
                    TypedExpr::scalar(list_expr)
                        .with_ty(Ty::app(Ty::Con("List".to_owned()), elem_ty)),
                )
            }
            "__mimoid_scala_sqrt" | "java.lang.Math.sqrt" => {
                let a = args.into_iter().next()?;
                let f = if a.is_float {
                    a.expr
                } else {
                    prim(PrimOp::IntToFloat, vec![a.expr])
                };
                Some(TypedExpr::float(prim(PrimOp::FSqrt, vec![f])))
            }
            "__mimoid_scala_ceil" | "java.lang.Math.ceil" => {
                let a = args.into_iter().next()?;
                let fv = self.fresh.fresh("_fc");
                let tv = self.fresh.fresh("_tc");
                let e = let_in(
                    &fv,
                    a.expr,
                    let_in(
                        &tv,
                        prim(
                            PrimOp::IntToFloat,
                            vec![prim(PrimOp::FloatToInt, vec![var(&fv)])],
                        ),
                        if_else(
                            prim(PrimOp::FGt, vec![var(&fv), var(&tv)]),
                            prim(PrimOp::FAdd, vec![var(&tv), float_lit(1.0)]),
                            var(&tv),
                        ),
                    ),
                );
                Some(TypedExpr::float(e))
            }
            "__mimoid_scala_floor" | "java.lang.Math.floor" => {
                let a = args.into_iter().next()?;
                let fv = self.fresh.fresh("_ff");
                let tv = self.fresh.fresh("_tf");
                let e = let_in(
                    &fv,
                    a.expr,
                    let_in(
                        &tv,
                        prim(
                            PrimOp::IntToFloat,
                            vec![prim(PrimOp::FloatToInt, vec![var(&fv)])],
                        ),
                        if_else(
                            prim(PrimOp::FLt, vec![var(&fv), var(&tv)]),
                            prim(PrimOp::FSub, vec![var(&tv), float_lit(1.0)]),
                            var(&tv),
                        ),
                    ),
                );
                Some(TypedExpr::float(e))
            }
            "scala.math.abs" | "math.abs" | "java.lang.Math.abs" => {
                let a = args.into_iter().next()?;
                if a.is_float {
                    return Some(TypedExpr::float(prim(PrimOp::FAbs, vec![a.expr])));
                }
                let av = self.fresh.fresh("_abs");
                let e = let_in(
                    &av,
                    a.expr,
                    if_else(
                        prim(PrimOp::Lt, vec![var(&av), int(0)]), // default: a negative number
                        prim(PrimOp::Neg, vec![var(&av)]),
                        var(&av),
                    ),
                );
                Some(TypedExpr::scalar(e))
            }
            "java.lang.Math.max" | "scala.math.max" | "math.max" if args.len() == 2 => {
                let mut it = args.into_iter();
                let a = it.next()?;
                let b = it.next()?;
                let (a, b) = self.as_singles(a, b);
                let is_f = a.is_float || b.is_float;
                let va = self.fresh.fresh("_mxa");
                let vb = self.fresh.fresh("_mxb");
                let ae = promote_if_needed(a.expr, a.is_float, is_f);
                let be = promote_if_needed(b.expr, b.is_float, is_f);
                let cmp = if is_f { PrimOp::FGe } else { PrimOp::Ge };
                let e = let_in(
                    &va,
                    ae,
                    let_in(
                        &vb,
                        be,
                        if_else(prim(cmp, vec![var(&va), var(&vb)]), var(&va), var(&vb)),
                    ),
                );
                Some(if is_f {
                    TypedExpr::float(e)
                } else {
                    TypedExpr::scalar(e)
                })
            }
            "java.lang.Math.min" | "scala.math.min" | "math.min" if args.len() == 2 => {
                let mut it = args.into_iter();
                let a = it.next()?;
                let b = it.next()?;
                let (a, b) = self.as_singles(a, b);
                let is_f = a.is_float || b.is_float;
                let va = self.fresh.fresh("_mna");
                let vb = self.fresh.fresh("_mnb");
                let ae = promote_if_needed(a.expr, a.is_float, is_f);
                let be = promote_if_needed(b.expr, b.is_float, is_f);
                let cmp = if is_f { PrimOp::FLe } else { PrimOp::Le };
                let e = let_in(
                    &va,
                    ae,
                    let_in(
                        &vb,
                        be,
                        if_else(prim(cmp, vec![var(&va), var(&vb)]), var(&va), var(&vb)),
                    ),
                );
                Some(if is_f {
                    TypedExpr::float(e)
                } else {
                    TypedExpr::scalar(e)
                })
            }
            "__mimoid_scala_round" | "scala.math.round" | "math.round" | "java.lang.Math.round" => {
                let a = args.into_iter().next()?;
                Some(self.rounded(a))
            }
            "Array" | "scala.Array" => Some(self.array_of(args)),
            "Vector" | "scala.Vector" => {
                let items = args.into_iter().map(|a| a.expr).collect();
                Some(TypedExpr::inst(vector(list_of(items)), VECTOR))
            }
            "Some" if args.len() == 1 => {
                let a = args.into_iter().next()?;
                let opt_ty = Ty::app(Ty::Con("Option".to_owned()), a.ty);
                Some(TypedExpr::scalar(make_con(TAG_SOME, "Some", vec![a.expr])).with_ty(opt_ty))
            }
            "Option" | "scala.Option" | "Option.apply" | "scala.Option.apply"
                if args.len() == 1 =>
            {
                let a = args.into_iter().next()?;
                let elem_ty = a.ty.clone();
                let opt_ty = Ty::app(Ty::Con("Option".to_owned()), elem_ty.clone());
                let expr = match elem_ty.head_con() {
                    Some("Null") => make_con(TAG_NONE, "None", Vec::new()),
                    Some(
                        "Byte" | "Short" | "Char" | "Int" | "Long" | "Float" | "Double" | "Boolean",
                    ) => make_con(TAG_SOME, "Some", vec![a.expr]),
                    _ if a.is_float => make_con(TAG_SOME, "Some", vec![a.expr]),
                    _ => {
                        let v = self.fresh.fresh("_opt");
                        let_in(
                            &v,
                            a.expr,
                            if_else(
                                equals_null(var(&v)),
                                make_con(TAG_NONE, "None", Vec::new()),
                                make_con(TAG_SOME, "Some", vec![var(&v)]),
                            ),
                        )
                    }
                };
                Some(TypedExpr::scalar(expr).with_ty(opt_ty))
            }
            _ => self.number_builtin(joined, &args),
        }
    }

    /// `l op r` as the call `l.op(r)`, or `r.op(l)` for an operator that ends with `:`.
    fn infix_method(
        &mut self,
        l: TypedExpr,
        op: &str,
        r: TypedExpr,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        let is_known = !op.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '`');
        if !op.ends_with(':') {
            if is_known && !self.has_member(&l, op) {
                return self.reject(unsupported_operator(node, op));
            }
            return self.called(node.span.end.offset, op, |ctx| {
                ctx.lower_method_call(l, op.trim_matches('`'), vec![r], node)
            });
        }
        if !self.has_member(&r, op) {
            return self.reject(unsupported_operator(node, op));
        }
        if self.by_name_argument(node).is_some() {
            return self.reject(unsupported_operator(node, op));
        }
        let first = self.fresh.fresh("_first");
        let argument = TypedExpr {
            expr: var(&first),
            ..l.clone()
        };
        let call = self.lower_method_call(r, op, vec![argument], node)?;
        Ok(TypedExpr {
            expr: let_in(first, l.expr, call.expr),
            ..call
        })
    }

    /// `Array(e, …)`
    fn array_of(&mut self, args: Vec<TypedExpr>) -> TypedExpr {
        let ty = args.first().map_or(Ty::Undetermined, |a| a.ty.clone());
        let array = self.fresh.fresh("_array");
        let length = int(args.len() as i64);
        let mut lets = Vec::new();
        let mut sets = Vec::new();
        let fill = match args.first() {
            Some(a) if a.is_float => float_lit(0.0),
            _ => int(0), // default: replaced by the elements
        };
        for (i, a) in args.into_iter().enumerate() {
            let v = self.fresh.fresh("_e");
            let set = prim(PrimOp::ArraySet, vec![var(&array), int(i as i64), var(&v)]);
            sets.push((self.fresh.fresh("_set"), set));
            lets.push((v, a.expr));
        }
        lets.push((array.clone(), prim(PrimOp::ArrayNew, vec![length, fill])));
        lets.extend(sets);
        TypedExpr {
            ty: Ty::app(Ty::Con("Array".to_owned()), ty),
            ..TypedExpr::array(bind_all(lets, var(array)))
        }
    }

    /// The arguments of `flatMap` of a collection, whose function then gives a list (ADR 0315, 2).
    /// An error is the code that stops at a function whose result has no known type.
    fn flat_map_argument(
        &mut self,
        recv: &TypedExpr,
        method: &str,
        mut args: Vec<TypedExpr>,
        node: &CstNode,
    ) -> Result<Vec<TypedExpr>, FrontendExpr> {
        if method != "flatMap" || flat_map_class(&recv.known_type()).is_none() {
            return Ok(args);
        }
        let [function] = &mut args[..] else {
            return Ok(args);
        };
        let result = match &function.full {
            Ty::Pi { cod, .. } => (**cod).clone(),
            _ => Ty::Undetermined,
        };
        let to_list = match result.head_con() {
            Some("List" | "Nothing") => return Ok(args),
            Some(class @ (RANGE | VECTOR)) => format!("{class}__toList"),
            Some("Option") => {
                let module = ModulePath::from_dotted("scala.runtime.Collections");
                qualified_symbol(&module, "optionList")
            }
            _ => {
                let start = &node.span.start;
                return Err(self.stop(&format!(
                    "{}:{}: cannot determine the type for `flatMap`",
                    start.line, start.column
                )));
            }
        };
        let (f, x) = (self.fresh.fresh("_f"), self.fresh.fresh("_x"));
        let body = app(to_list, vec![call_function(var(&f), vec![var(&x)])]);
        let scope = BTreeSet::from([f.clone()]);
        let closure = self.lift_closure(vec![x], body, &scope);
        function.expr = let_in(f, function.expr.clone(), closure);
        Ok(args)
    }

    /// `xs.sum` by the type of the elements, or `None` if `recv` is no list.
    fn sum(&mut self, recv: &TypedExpr, node: &CstNode) -> Option<TypedExpr> {
        let ty = recv.known_type();
        if !matches!(ty.head_con(), Some("List" | VECTOR)) {
            return None;
        }
        let item = element_of(&ty).unwrap_or(Ty::Undetermined);
        let name = match item.head_con() {
            Some(name @ ("Byte" | "Short" | "Char" | "Int" | "Long" | "Float" | "Double")) => name,
            Some(BIG_INT) => "BigInt",
            _ => {
                let start = &node.span.start;
                let stop = self.stop(&format!(
                    "{}:{}: cannot determine the type for `sum`",
                    start.line, start.column
                ));
                return Some(TypedExpr::scalar(stop));
            }
        };
        let list = self.list_from(recv.clone(), &ty, item.clone());
        let module = ModulePath::from_dotted("scala.runtime.Collections");
        let sum = app(
            qualified_symbol(&module, &format!("sum{name}")),
            vec![list.expr],
        );
        Some(self.of_type(TypedExpr::scalar(sum), &item))
    }

    fn enum_method_matches_arity(&self, esym: &str, method: &str, arg_count: usize) -> bool {
        self.class_metas
            .get(esym)
            .and_then(|m| m.methods.iter().find(|d| d.name == method))
            .is_none_or(|d| d.arity == arg_count)
    }

    fn overloaded_method(
        &mut self,
        recv: &TypedExpr,
        method: &str,
        args: &[TypedExpr],
        node: &CstNode,
    ) -> Result<Option<TypedExpr>, String> {
        let Some(class) = recv
            .class_sym
            .as_ref()
            .and_then(|s| self.class_metas.get(s))
            .cloned()
        else {
            return Ok(None);
        };
        let candidates: Vec<_> = class.methods.iter().filter(|m| m.name == method).collect();
        if candidates.len() < 2 {
            return Ok(None);
        }
        let suffix = |m: &&ClassMethodMeta| suffix_of(&m.param_lists, m.param_types.clone());
        let found = self.call_overload.take();
        if let Some(selected) =
            found_overload(found, candidates.iter().copied(), suffix, method, node)?
        {
            return Ok(Some(
                self.call_selected_method(recv, &class, selected, args),
            ));
        }
        let types = args.iter().map(overload_argument_type).collect::<Vec<_>>();
        let mut matches = candidates.iter().filter(|m| {
            m.param_types.len() == types.len()
                && m.param_types
                    .iter()
                    .zip(&types)
                    .all(|(a, b)| a == b || *a == Ty::Undetermined || *b == Ty::Undetermined)
        });
        let span = node.span.start;
        let Some(selected) = matches.next() else {
            return Err(format!(
                "{}:{}: no overload of `{method}`",
                span.line, span.column
            ));
        };
        if matches.next().is_some() {
            return Err(format!(
                "{}:{}: ambiguous name `{method}`",
                span.line, span.column
            ));
        }
        Ok(Some(
            self.call_selected_method(recv, &class, selected, args),
        ))
    }

    fn call_selected_method(
        &mut self,
        recv: &TypedExpr,
        class: &ScalaClassMeta,
        selected: &ClassMethodMeta,
        args: &[TypedExpr],
    ) -> TypedExpr {
        let name = overloaded_name(class, selected);
        let mut values: Vec<_> = args.iter().map(|v| v.expr.clone()).collect();
        let call = match class.kind {
            ClassKind::CaseClass | ClassKind::Enum => {
                values.insert(0, recv.expr.clone());
                app(format!("{}__{name}", class.symbol), values)
            }
            _ => vt_call(
                recv.expr.clone(),
                vt_key_method(&name),
                values,
                Vec::new(),
                &mut self.fresh,
            ),
        };
        let ty = crate::typeck::parse_type_text(&selected.ret_ty, &self.current_type_params);
        self.with_known_ty(call, ty)
    }

    fn lower_method_call(
        &mut self,
        recv: TypedExpr,
        method: &str,
        args: Vec<TypedExpr>,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        if let Some(overload) = self.overloaded_method(&recv, method, &args, node)? {
            return Ok(overload);
        }
        let args = match self.flat_map_argument(&recv, method, args, node) {
            Ok(args) => args,
            Err(stop) => return Ok(TypedExpr::scalar(stop)),
        };
        if args.is_empty()
            && recv.class_sym.is_none()
            && matches!(
                method,
                "length"
                    | "toByte"
                    | "toShort"
                    | "toInt"
                    | "toLong"
                    | "toChar"
                    | "toDouble"
                    | "toFloat"
                    | "toString"
            )
        {
            return self.lower_property(recv, method, node);
        }
        if let Some(csym) = recv.class_sym.as_deref()
            && matches!(csym, OUTPUT_STREAM_WRITER | BUFFERED_WRITER | PRINT_WRITER)
        {
            match (csym, method, args.as_slice()) {
                (_, "flush" | "close", []) => {
                    return Ok(
                        self.call_direct_member(&format!("{csym}__{method}"), vec![recv.expr])
                    );
                }
                (BUFFERED_WRITER, "newLine", []) => {
                    return Ok(
                        self.call_direct_member(&format!("{csym}__newLine"), vec![recv.expr])
                    );
                }
                (_, "write", [arg]) => {
                    let s = self.text(arg.clone());
                    return Ok(
                        self.call_direct_member(&format!("{csym}__writeStr"), vec![recv.expr, s])
                    );
                }
                (PRINT_WRITER, "print", [arg]) => {
                    let s = self.text(arg.clone());
                    return Ok(
                        self.call_direct_member(&format!("{csym}__printStr"), vec![recv.expr, s])
                    );
                }
                (PRINT_WRITER, "println", []) => {
                    return Ok(
                        self.call_direct_member(&format!("{csym}__printlnEmpty"), vec![recv.expr])
                    );
                }
                (PRINT_WRITER, "println", [arg]) => {
                    let s = self.text(arg.clone());
                    return Ok(
                        self.call_direct_member(&format!("{csym}__printlnStr"), vec![recv.expr, s])
                    );
                }
                _ => {}
            }
        }
        if recv.class_sym.as_deref() == Some(ATOMIC_LONG) {
            match (method, args.as_slice()) {
                (
                    "get" | "getAndIncrement" | "incrementAndGet" | "getAndDecrement"
                    | "decrementAndGet" | "longValue",
                    [],
                ) => {
                    let out = self
                        .call_direct_member(&format!("{ATOMIC_LONG}__{method}"), vec![recv.expr]);
                    return Ok(TypedExpr {
                        ty: Ty::Con("Long".to_owned()),
                        ..out
                    });
                }
                ("intValue", []) => {
                    let out = self
                        .call_direct_member(&format!("{ATOMIC_LONG}__intValue"), vec![recv.expr]);
                    return Ok(TypedExpr {
                        ty: Ty::Con("Int".to_owned()),
                        ..out
                    });
                }
                ("toString", []) => {
                    let out = self
                        .call_direct_member(&format!("{ATOMIC_LONG}__toString"), vec![recv.expr]);
                    return Ok(TypedExpr::text(out.expr));
                }
                ("set" | "lazySet", [arg]) => {
                    return Ok(self.call_direct_member(
                        &format!("{ATOMIC_LONG}__{method}"),
                        vec![recv.expr, arg.expr.clone()],
                    ));
                }
                ("getAndSet" | "getAndAdd" | "addAndGet", [arg]) => {
                    let out = self.call_direct_member(
                        &format!("{ATOMIC_LONG}__{method}"),
                        vec![recv.expr, arg.expr.clone()],
                    );
                    return Ok(TypedExpr {
                        ty: Ty::Con("Long".to_owned()),
                        ..out
                    });
                }
                ("compareAndSet", [expect, update]) => {
                    let out = self.call_direct_member(
                        &format!("{ATOMIC_LONG}__compareAndSet"),
                        vec![recv.expr, expect.expr.clone(), update.expr.clone()],
                    );
                    return Ok(TypedExpr::boolean(out.expr));
                }
                _ => {}
            }
        }
        if recv.class_sym.as_deref() == Some(BYTE_BUFFER)
            && let ("getLong" | "position" | "remaining", []) = (method, args.as_slice())
        {
            let out = self.call_direct_member(&format!("{BYTE_BUFFER}__{method}"), vec![recv.expr]);
            let ty = if method == "getLong" { "Long" } else { "Int" };
            return Ok(TypedExpr {
                ty: Ty::Con(ty.to_owned()),
                ..out
            });
        }
        if recv.class_sym.as_deref() == Some(JPATH) {
            match (method, args.as_slice()) {
                ("toRealPath", []) => {
                    let out =
                        self.call_direct_member(&format!("{JPATH}__toRealPath"), vec![recv.expr]);
                    return Ok(TypedExpr::inst(out.expr, JPATH.to_owned()));
                }
                ("toString", []) => {
                    let out =
                        self.call_direct_member(&format!("{JPATH}__toString"), vec![recv.expr]);
                    return Ok(TypedExpr::text(out.expr));
                }
                _ => {}
            }
        }
        if recv.class_sym.as_deref() == Some(RANDOM)
            && let Some(out) = self.lower_random_method(recv.clone(), method, args.clone())
        {
            return Ok(out);
        }
        if recv.class_sym.as_deref() == Some(BAOS) {
            match (method, args.as_slice()) {
                ("write", [arg]) => {
                    let target = if arg.is_array || arg.ty.head_con() == Some("Array") {
                        "writeBytes"
                    } else {
                        "writeByte"
                    };
                    return Ok(self.call_direct_member(
                        &format!("{BAOS}__{target}"),
                        vec![recv.expr, arg.expr.clone()],
                    ));
                }
                ("size" | "toByteArray" | "reset" | "toString", []) => {
                    let out =
                        self.call_direct_member(&format!("{BAOS}__{method}"), vec![recv.expr]);
                    return Ok(match method {
                        "toByteArray" => TypedExpr {
                            is_array: true,
                            ty: Ty::app(Ty::Con("Array".to_owned()), Ty::Con("Byte".to_owned())),
                            ..out
                        },
                        "toString" => TypedExpr::text(out.expr),
                        "size" => TypedExpr {
                            ty: Ty::Con("Int".to_owned()),
                            ..out
                        },
                        _ => out,
                    });
                }
                _ => {}
            }
        }
        if method == "trim" && recv.is_text() && args.is_empty() {
            return self.lower_property(recv, "trim", node);
        }
        if method == "stripMargin" && recv.is_text() && args.is_empty() {
            return self.lower_property(recv, "stripMargin", node);
        }
        if method == "replaceAll" && recv.is_text() && args.len() == 2 {
            let pat = self.compile_pattern(node, &args[0..1])?;
            let matcher = self.pattern_matcher(pat, recv);
            return Ok(self.matcher_replace_all(matcher, args[1].clone()));
        }
        if args.is_empty()
            && matches!(
                method,
                exceptions::GET_MESSAGE | "toString" | "toUpperCase" | "toLowerCase"
            )
        {
            return self.lower_property(recv, method, node);
        }
        if matches!(
            recv.ty.head_con().or_else(|| recv.full.head_con()),
            Some("Pattern" | "java.util.regex.Pattern")
        ) && method == "matcher"
            && args.len() == 1
        {
            return Ok(self.pattern_matcher(recv, args[0].clone()));
        }
        if matches!(
            recv.ty.head_con().or_else(|| recv.full.head_con()),
            Some("Matcher" | "java.util.regex.Matcher")
        ) {
            match (method, args.as_slice()) {
                ("replaceAll", [repl]) => {
                    return Ok(self.matcher_replace_all(recv, repl.clone()));
                }
                ("find", []) => return Ok(self.matcher_find(recv)),
                ("matches", []) => return Ok(self.matcher_matches(recv)),
                _ => {}
            }
        }
        if method == "matches" && recv.is_text() && args.len() == 1 {
            return self.string_matches(node, recv, &args);
        }
        if method == "equals"
            && let [arg] = &args[..]
            && let Some(same) = self.equals_method(&recv, arg)
        {
            return Ok(same);
        }
        let library = library_type_name(&recv);
        if method == "charAt"
            && args.len() == 1
            && recv.class_sym.is_none()
            && library.as_deref().is_none_or(|t| t == "String")
        {
            let read = self.char_at(recv.expr, args[0].expr.clone());
            return Ok(TypedExpr::scalar(read).with_ty(Ty::Con("Char".to_owned())));
        }
        if method == "substring" && recv.is_text() && matches!(args.len(), 1 | 2) {
            let args = args.into_iter().map(|a| a.expr).collect();
            return Ok(Self::substring(recv, args));
        }
        if matches!(
            method,
            "startsWith" | "endsWith" | "stripPrefix" | "stripSuffix"
        ) && recv.is_text()
            && args.len() == 1
        {
            let module = ModulePath::from_dotted("scala.runtime.Numbers");
            let call = app(
                qualified_symbol(&module, method),
                vec![recv.expr, args[0].expr.clone()],
            );
            return Ok(if matches!(method, "startsWith" | "endsWith") {
                TypedExpr::boolean(call)
            } else {
                TypedExpr::text(call)
            });
        }
        if method == "compareTo" && recv.is_text() && args.len() == 1 {
            let module = ModulePath::from_dotted("scala.runtime.StringOrder");
            let order = app(
                qualified_symbol(&module, "compare"),
                vec![recv.expr, args[0].expr.clone()],
            );
            return Ok(TypedExpr::scalar(order).with_ty(Ty::Con("Int".to_owned())));
        }
        // `c.xs(i)` reads an element of the array in the field `xs`.
        if args.len() == 1
            && let Some(Ty::App(head, elem)) = recv
                .class_sym
                .as_deref()
                .and_then(|c| self.field_type(c, method))
            && head.head_con() == Some("Array")
        {
            let array = self.lower_property(recv, method, node)?;
            let read = self.array_get(array.expr, args[0].expr.clone());
            return Ok(self.with_known_ty(read, (*elem).clone()));
        }
        if method == "apply" && recv.is_array && args.len() == 1 {
            let read = self.array_get(recv.expr, args[0].expr.clone());
            return Ok(TypedExpr::scalar(read));
        }
        let arg_tys: Vec<Ty> = args.iter().map(|a| a.known_type()).collect();
        let arg_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
        if library.is_some() {
            return match self.try_lower_extension_call(&recv, method, &arg_exprs, &arg_tys) {
                Some(call) => Ok(call),
                None => self.unknown_member(&recv, method, node),
            };
        }
        if let Some(ref csym) = recv.class_sym
            && let Some(meta) = self.class_metas.get(csym).cloned()
            && let Some(fn_sym) = self.case_class_method_symbol(&meta, method)
        {
            let ty = self.method_result(csym, method);
            let mut call_args = vec![recv.expr];
            call_args.extend(arg_exprs);
            let call = self.call_direct_member(&fn_sym, call_args);
            return Ok(if call.ty == Ty::Undetermined {
                self.with_known_ty(call.expr, ty)
            } else {
                call
            });
        }
        let has_native_member = recv.class_sym.is_some() && self.all_class_members.contains(method);
        if recv.class_sym.is_some()
            && (has_native_member || !self.has_extension(&recv, method, arg_exprs.len()))
        {
            if self.lacks_member(&recv, method) {
                return self.unknown_member(&recv, method, node);
            }
            let mut extra_alts = Vec::new();
            self.add_enum_method_alts(method, &arg_exprs, &mut extra_alts);
            self.add_case_class_method_alts(
                recv.class_sym.as_deref(),
                method,
                &arg_exprs,
                &mut extra_alts,
            );
            let ty = recv
                .class_sym
                .as_deref()
                .map_or(Ty::Undetermined, |c| self.method_result(c, method));
            let stop = self.unknown_member(&recv, method, node)?.expr;
            let (key, mut all) = self.method_key(recv.class_sym.as_deref(), method);
            all.extend(arg_exprs);
            let call = vt_call_or(recv.expr, key, all, extra_alts, stop, &mut self.fresh);
            return Ok(self.with_known_ty(call, ty));
        }
        if let Some(ext_te) = self.try_lower_extension_call(&recv, method, &arg_exprs, &arg_tys) {
            return Ok(ext_te);
        }
        if self.all_class_members.contains(method) {
            let mut extra_alts = Vec::new();
            self.add_enum_method_alts(method, &arg_exprs, &mut extra_alts);
            self.add_case_class_method_alts(None, method, &arg_exprs, &mut extra_alts);
            let stop = self.unknown_member(&recv, method, node)?.expr;
            return Ok(TypedExpr::scalar(vt_call_or(
                recv.expr,
                vt_key_method(method),
                arg_exprs,
                extra_alts,
                stop,
                &mut self.fresh,
            )));
        }
        self.unknown_member(&recv, method, node)
    }

    /// Whether the class of `recv` is known not to have the member `name`. A trait and the
    /// class being lowered can get it from a class that they are mixed into.
    fn lacks_member(&self, recv: &TypedExpr, name: &str) -> bool {
        let Some(class) = &recv.class_sym else {
            return false;
        };
        if self.current_class.as_ref() == Some(class) {
            return false;
        }
        let ancestors = linearized_ancestors(class, &self.class_metas);
        let mut metas = ancestors.iter().map(|a| self.class_metas.get(a));
        let own = self.class_metas.get(class).map(|m| m.kind);
        !matches!(own, None | Some(ClassKind::Trait))
            && !self.field_accessors.contains_key(name)
            && metas.all(|m| {
                m.is_some_and(|m| {
                    m.parent_refs
                        .iter()
                        .all(|p| resolve_parent(&m.module_path, p, &self.class_metas).is_some())
                        && field_of(m, name).is_none()
                        && m.methods.iter().all(|d| d.name != name)
                })
            })
    }

    fn call_direct_member(&mut self, fn_sym: &str, call_args: Vec<FrontendExpr>) -> TypedExpr {
        let mut out_cs = self.fn_ret_class.get(fn_sym).cloned();
        let out_ty = self.normalize_seq_ty(
            self.def_sigs
                .get(fn_sym)
                .map(|s| strip_vars_and_metas(&s.return_ty))
                .unwrap_or(Ty::Undetermined),
        );
        if out_cs.is_none()
            && let Some(hc) = ty_head_con(&out_ty)
        {
            out_cs = self.resolve_class_by_parts(&[hc.to_owned()]);
        }
        TypedExpr {
            expr: self.call_of(fn_sym, call_args),
            is_float: out_ty == Ty::Con("Double".to_owned()),
            is_array: out_ty.head_con() == Some("Array"),
            is_str: out_ty == Ty::Con("String".to_owned()),
            is_fn: false,
            class_sym: out_cs,
            ty: out_ty,
            full: Ty::Undetermined,
        }
    }

    fn has_extension(&self, recv: &TypedExpr, method: &str, arg_len: usize) -> bool {
        self.receiver_types(recv)
            .iter()
            .any(|ty| self.has_matching_extension(ty, method, arg_len))
    }

    fn has_matching_extension(&self, recv_ty: &Ty, method: &str, arg_len: usize) -> bool {
        if *recv_ty == Ty::Undetermined {
            return self
                .ext_cands
                .iter()
                .filter(|c| c.method_name == method && c.value_params.len() == arg_len)
                .count()
                == 1;
        }
        self.ext_cands.iter().any(|c| {
            if c.method_name != method || c.value_params.len() != arg_len {
                return false;
            }
            let mut s = Subst::new();
            let vmap = fresh_var_map(&c.type_params, &mut s);
            let inst_recv = instantiate_ty(&c.receiver_ty, &vmap);
            unify(&mut s, &inst_recv, recv_ty).is_ok()
        })
    }

    /// The type of `recv`, and the classes that it extends, whose extension methods it has.
    fn receiver_types(&self, recv: &TypedExpr) -> Vec<Ty> {
        let mut types = vec![self.normalize_seq_ty(recv.ty.clone())];
        if let Some(class) = recv.class_sym.as_deref().filter(|c| !is_library_class(c)) {
            for ancestor in linearized_ancestors(class, &self.class_metas)
                .iter()
                .filter(|a| *a != class)
            {
                let params = self.env.inference.data.get(ancestor);
                let params = params.map_or(0, |d| d.params.len());
                types.push(Ty::apps(
                    Ty::Con(symbol_name(ancestor)),
                    vec![Ty::Undetermined; params],
                ));
            }
        }
        types
    }

    fn try_lower_extension_call(
        &mut self,
        recv: &TypedExpr,
        method: &str,
        arg_exprs: &[FrontendExpr],
        arg_tys: &[Ty],
    ) -> Option<TypedExpr> {
        let cands = self.ext_cands.clone();
        if recv.ty == Ty::Undetermined {
            let matching_count = cands
                .iter()
                .filter(|c| c.method_name == method && c.value_params.len() == arg_exprs.len())
                .count();
            if matching_count != 1 {
                return None;
            }
        }
        let recv_tys = self.receiver_types(recv);
        for (recv_ty, cand) in recv_tys
            .iter()
            .flat_map(|t| cands.iter().map(move |c| (t, c)))
        {
            if cand.method_name != method || cand.value_params.len() != arg_exprs.len() {
                continue;
            }
            let mut s = Subst::new();
            let vmap = fresh_var_map(&cand.type_params, &mut s);
            let inst_recv = instantiate_ty(&cand.receiver_ty, &vmap);
            if unify(&mut s, &inst_recv, recv_ty).is_err() {
                continue;
            }
            for (vp, aty) in cand.value_params.iter().zip(arg_tys) {
                if *aty != Ty::Undetermined {
                    let inst_vp = instantiate_ty(vp, &vmap);
                    if unify(&mut s, &inst_vp, aty).is_err() {
                        let norm = choose::source_type(aty);
                        if unify(&mut s, &inst_vp, &norm).is_err()
                            && let (
                                Ty::Pi {
                                    dom: d1, cod: c1, ..
                                },
                                Ty::Pi {
                                    dom: d2, cod: c2, ..
                                },
                            ) = (&inst_vp, &norm)
                        {
                            let _ = unify(&mut s, d1, d2.as_ref());
                            let _ = unify(&mut s, c1, c2.as_ref());
                        }
                    }
                }
            }
            let dummy = CstNode {
                is_token: false,
                kind: String::new(),
                label: None,
                text: String::new(),
                span: Default::default(),
                children: Vec::new(),
            };
            let mut call_args = Vec::new();
            if let Some(ref ctor) = cand.via_wrapper_ctor {
                call_args.push(self.call_of(ctor, vec![recv.expr.clone()]));
            } else {
                let mut ok = true;
                for imp_ty in &cand.leading_implicits {
                    let req = s.apply(&instantiate_ty(imp_ty, &vmap));
                    match self.resolve_implicit_for(&req, &dummy) {
                        Ok(d) => call_args.push(self.emit_resolved_dict(&d).expr),
                        Err(_) => {
                            ok = false;
                            break;
                        }
                    }
                }
                if !ok {
                    continue;
                }
                call_args.push(recv.expr.clone());
                for imp_ty in &cand.trailing_implicits {
                    let req = s.apply(&instantiate_ty(imp_ty, &vmap));
                    match self.resolve_implicit_for(&req, &dummy) {
                        Ok(d) => call_args.push(self.emit_resolved_dict(&d).expr),
                        Err(_) => {
                            ok = false;
                            break;
                        }
                    }
                }
                if !ok {
                    continue;
                }
            }
            call_args.extend(arg_exprs.iter().cloned());
            let out_ty = strip_metas(&s.apply(&instantiate_ty(&cand.return_ty, &vmap)));
            let call = self.call_of(&cand.target_symbol, call_args);
            return Some(TypedExpr {
                is_array: out_ty.head_con() == Some("Array"),
                ..TypedExpr::scalar(call).with_ty(out_ty)
            });
        }
        None
    }

    /// `recv.prop` without arguments. `node` is the place in messages.
    fn lower_property(
        &mut self,
        recv: TypedExpr,
        prop: &str,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        if prop == "sum"
            && let Some(sum) = self.sum(&recv, node)
        {
            return Ok(sum);
        }
        let int_ty = || Ty::Con("Int".to_owned());
        let library = library_type_name(&recv);
        if prop == "length" {
            if recv.is_array || library.as_deref() == Some("Array") {
                let len = prim(PrimOp::ArrayLen, vec![recv.expr]);
                return Ok(TypedExpr::scalar(len).with_ty(int_ty()));
            }
            if recv.is_text() {
                let len = prim(PrimOp::StrLen, vec![recv.expr]);
                return Ok(TypedExpr::scalar(len).with_ty(int_ty()));
            }
            if type_name(&recv).is_none() {
                // A string, an array and a list have different lengths (ADR 0307).
                return self.unknown_member(&recv, prop, node);
            }
        }
        if prop == "isEmpty" && recv.is_text() {
            let empty = prim(
                PrimOp::Eq,
                vec![prim(PrimOp::StrLen, vec![recv.expr]), int(0)], // default: empty string length
            );
            return Ok(TypedExpr::boolean(empty));
        }
        if prop == "last" && recv.is_text() {
            let s = self.fresh.fresh("_s");
            let idx = prim(
                PrimOp::Sub,
                vec![prim(PrimOp::StrLen, vec![var(&s)]), int(1)], // default: last byte offset
            );
            let read = self.char_at(var(&s), idx);
            return Ok(
                TypedExpr::scalar(let_in(&s, recv.expr, read)).with_ty(Ty::Con("Char".to_owned()))
            );
        }
        // A value of an unknown type is still taken as an integer (ADR 0305).
        let scalar = recv.class_sym.is_none() && !is_not_scalar(&recv);
        if scalar && let "toByte" | "toShort" | "toChar" | "toInt" | "toLong" = prop {
            return Ok(self.integer_of(recv, &prop[2..]));
        }
        if scalar && prop == "toFloat" {
            return Ok(self.single_of(recv));
        }
        if scalar && prop == "toDouble" {
            return Ok(TypedExpr::float(if recv.is_float {
                recv.expr
            } else {
                prim(PrimOp::IntToFloat, vec![recv.expr])
            }));
        }
        if prop == "toString" {
            if let Some(text) = self.known_text(&recv) {
                return Ok(TypedExpr::text(text));
            }
            if scalar {
                return Ok(TypedExpr::text(to_text(recv)));
            }
        }
        if recv.class_sym.as_deref() == Some(BYTE_BUFFER)
            && matches!(prop, "getLong" | "position" | "remaining")
        {
            let out = self.call_direct_member(&format!("{BYTE_BUFFER}__{prop}"), vec![recv.expr]);
            let ty = if prop == "getLong" { "Long" } else { "Int" };
            return Ok(TypedExpr {
                ty: Ty::Con(ty.to_owned()),
                ..out
            });
        }
        if recv.class_sym.as_deref() == Some(JPATH) {
            if prop == "toRealPath" {
                let out = self.call_direct_member(&format!("{JPATH}__toRealPath"), vec![recv.expr]);
                return Ok(TypedExpr::inst(out.expr, JPATH.to_owned()));
            }
            if prop == "toString" {
                let out = self.call_direct_member(&format!("{JPATH}__toString"), vec![recv.expr]);
                return Ok(TypedExpr::text(out.expr));
            }
        }
        if recv.class_sym.as_deref() == Some(RANDOM)
            && let Some(out) = self.lower_random_method(recv.clone(), prop, Vec::new())
        {
            return Ok(out);
        }
        if recv.class_sym.as_deref() == Some(BAOS)
            && matches!(prop, "size" | "toByteArray" | "reset" | "toString")
        {
            let out = self.call_direct_member(&format!("{BAOS}__{prop}"), vec![recv.expr]);
            return Ok(match prop {
                "toByteArray" => TypedExpr {
                    is_array: true,
                    ty: Ty::app(Ty::Con("Array".to_owned()), Ty::Con("Byte".to_owned())),
                    ..out
                },
                "toString" => TypedExpr::text(out.expr),
                "size" => TypedExpr {
                    ty: Ty::Con("Int".to_owned()),
                    ..out
                },
                _ => out,
            });
        }
        if prop == "toUpper" && recv.ty.head_con() == Some("Char") {
            let cv = self.fresh.fresh("_ch");
            let is_lower = if_else(
                prim(PrimOp::Ge, vec![var(&cv), int(b'a' as i64)]),
                prim(PrimOp::Le, vec![var(&cv), int(b'z' as i64)]),
                bool_lit(false), // default: non-lowercase char is unchanged
            );
            let expr = let_in(
                &cv,
                recv.expr,
                if_else(
                    is_lower,
                    prim(PrimOp::Sub, vec![var(&cv), int(32)]),
                    var(&cv),
                ),
            );
            return Ok(TypedExpr::scalar(expr).with_ty(Ty::Con("Char".to_owned())));
        }
        if prop == "toLower" && recv.ty.head_con() == Some("Char") {
            let cv = self.fresh.fresh("_ch");
            let is_upper = if_else(
                prim(PrimOp::Ge, vec![var(&cv), int(b'A' as i64)]),
                prim(PrimOp::Le, vec![var(&cv), int(b'Z' as i64)]),
                bool_lit(false), // default: non-uppercase char is unchanged
            );
            let expr = let_in(
                &cv,
                recv.expr,
                if_else(
                    is_upper,
                    prim(PrimOp::Add, vec![var(&cv), int(32)]),
                    var(&cv),
                ),
            );
            return Ok(TypedExpr::scalar(expr).with_ty(Ty::Con("Char".to_owned())));
        }
        if prop == "isDigit" && recv.ty.head_con() == Some("Char") {
            let cv = self.fresh.fresh("_ch");
            let is_dig = if_else(
                prim(PrimOp::Ge, vec![var(&cv), int(b'0' as i64)]),
                prim(PrimOp::Le, vec![var(&cv), int(b'9' as i64)]),
                bool_lit(false), // default: non-digit char is false
            );
            return Ok(TypedExpr::boolean(let_in(&cv, recv.expr, is_dig)));
        }
        if prop == "toUpperCase" && recv.is_text() {
            let module = ModulePath::from_dotted("scala.runtime.StringOrder");
            let upper = app(qualified_symbol(&module, "toUpperCase"), vec![recv.expr]);
            return Ok(TypedExpr::text(upper));
        }
        if prop == "toLowerCase" && recv.is_text() {
            let module = ModulePath::from_dotted("scala.runtime.StringOrder");
            let lower = app(qualified_symbol(&module, "toLowerCase"), vec![recv.expr]);
            return Ok(TypedExpr::text(lower));
        }
        if prop == "trim" && recv.is_text() {
            let module = ModulePath::from_dotted("scala.runtime.StringOrder");
            let trimmed = app(qualified_symbol(&module, "trim"), vec![recv.expr]);
            return Ok(TypedExpr::text(trimmed));
        }
        if prop == "stripMargin" && recv.is_text() {
            let module = ModulePath::from_dotted("scala.runtime.StringOrder");
            let stripped = app(qualified_symbol(&module, "stripMargin"), vec![recv.expr]);
            return Ok(TypedExpr::text(stripped));
        }
        if prop == "r" && recv.is_text() {
            let made = app(format!("{REGEX}__new"), vec![recv.expr]);
            return Ok(TypedExpr::inst(made, REGEX.to_owned()));
        }
        if library.is_some() {
            return match self.try_lower_extension_call(&recv, prop, &[], &[]) {
                Some(call) => Ok(call),
                None => self.unknown_member(&recv, prop, node),
            };
        }
        // Tuple field access `._1` .. `._4`
        if let Some(rest) = prop.strip_prefix('_')
            && let Ok(idx1) = rest.parse::<usize>()
            && (1..=4).contains(&idx1)
        {
            let idx = idx1 - 1;
            let mut alts = Vec::new();
            for (arity, tag, cname) in [
                (2, TAG_TUPLE2, "_Tuple2"),
                (3, TAG_TUPLE3, "_Tuple3"),
                (4, TAG_TUPLE4, "_Tuple4"),
            ] {
                if idx < arity {
                    let binds: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_t")).collect();
                    let body = var(&binds[idx]);
                    alts.push(FrontendAlt {
                        tag,
                        ctor_name: cname.to_owned(),
                        bindings: binds,
                        body,
                    });
                }
            }
            return Ok(TypedExpr::scalar(case_expr(recv.expr, alts, None)));
        }
        // Known static enum / case class method without parens (e.g. `E.A.code`)
        if let Some(ref csym) = recv.class_sym
            && let Some(meta) = self.class_metas.get(csym).cloned()
            && let Some(fn_sym) = self.case_class_method_symbol(&meta, prop)
        {
            let ty = self.method_result(csym, prop);
            let call = self.call_direct_member(&fn_sym, vec![recv.expr]);
            return Ok(if call.ty == Ty::Undetermined {
                self.with_known_ty(call.expr, ty)
            } else {
                call
            });
        }
        if recv.class_sym.is_none()
            && recv.ty != Ty::Undetermined
            && let Some(ext_te) = self.try_lower_extension_call(&recv, prop, &[], &[])
        {
            return Ok(ext_te);
        }
        let mut extra_alts = if prop == exceptions::GET_MESSAGE {
            self.message_alts()
        } else {
            Vec::new()
        };
        // Case class field access
        if let Some(cands) = self.field_accessors.get(prop) {
            for (cname, tag, arity, idx, cell) in cands {
                let binds: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_cf")).collect();
                let mut body = var(&binds[*idx]);
                if *cell {
                    body = prim(PrimOp::RefGet, vec![body]);
                }
                extra_alts.push(FrontendAlt {
                    tag: *tag,
                    ctor_name: cname.clone(),
                    bindings: binds,
                    body,
                });
            }
        }
        if let Some(class) = &recv.class_sym
            && extra_alts.iter().all(|a| a.ctor_name != *class)
            && let Some(alt) = self.read_alt(class, prop)
        {
            extra_alts.push(alt);
        }
        // Enum and case class methods when receiver static type is an ancestor or not tracked
        self.add_enum_method_alts(prop, &[], &mut extra_alts);
        self.add_case_class_method_alts(recv.class_sym.as_deref(), prop, &[], &mut extra_alts);
        if recv.class_sym.is_some()
            && (self.all_class_members.contains(prop) || !self.has_extension(&recv, prop, 0))
        {
            if extra_alts.is_empty() && self.lacks_member(&recv, prop) {
                return self.unknown_member(&recv, prop, node);
            }
            let ty = recv
                .class_sym
                .as_deref()
                .map_or(Ty::Undetermined, |c| self.member_type(c, prop));
            let stop = self.unknown_member(&recv, prop, node)?.expr;
            let (key, types) = self.method_key(recv.class_sym.as_deref(), prop);
            let read = vt_call_or(recv.expr, key, types, extra_alts, stop, &mut self.fresh);
            return Ok(self.with_known_ty(read, ty));
        }
        if !extra_alts.is_empty() {
            // The receiver of an unknown type may also be an instance of a class.
            let stop = self.unknown_member(&recv, prop, node)?.expr;
            return Ok(TypedExpr::scalar(vt_call_or(
                recv.expr,
                vt_key_method(prop),
                Vec::new(),
                extra_alts,
                stop,
                &mut self.fresh,
            )));
        }
        if let Some(ext_te) = self.try_lower_extension_call(&recv, prop, &[], &[]) {
            return Ok(ext_te);
        }
        if self.all_class_members.contains(prop) {
            let stop = self.unknown_member(&recv, prop, node)?.expr;
            return Ok(TypedExpr::scalar(vt_call_or(
                recv.expr,
                vt_key_method(prop),
                Vec::new(),
                Vec::new(),
                stop,
                &mut self.fresh,
            )));
        }
        self.unknown_member(&recv, prop, node)
    }

    fn case_class_method_symbol(&self, meta: &ScalaClassMeta, name: &str) -> Option<String> {
        if !matches!(meta.kind, ClassKind::Enum | ClassKind::CaseClass) {
            return None;
        }
        if meta
            .methods
            .iter()
            .any(|m| m.name == name && !m.is_abstract)
        {
            return Some(format!("{}__{name}", meta.symbol));
        }
        if meta.kind == ClassKind::CaseClass
            && linearized_ancestors(&meta.symbol, &self.class_metas)
                .iter()
                .skip(1)
                .filter_map(|s| self.class_metas.get(s))
                .any(|anc| {
                    anc.methods.iter().any(|m| {
                        !(anc.symbol == "scala__Throwable" && m.name == exceptions::GET_MESSAGE)
                            && m.name == name
                            && !m.is_abstract
                    })
                })
        {
            return Some(format!("{}__inh_{name}", meta.symbol));
        }
        None
    }

    fn add_enum_method_alts(
        &mut self,
        method: &str,
        arg_exprs: &[FrontendExpr],
        extra_alts: &mut Vec<FrontendAlt>,
    ) {
        let Some(ecands) = self.enum_by_method.get(method).cloned() else {
            return;
        };
        for (esym, csym, tag, arity) in ecands {
            if !self.enum_method_matches_arity(&esym, method, arg_exprs.len()) {
                continue;
            }
            let binds: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_ef")).collect();
            let scrut_var = self.fresh.fresh("_escr");
            let recon = make_con(tag, csym.clone(), binds.iter().map(var).collect());
            let mut call_args = vec![var(&scrut_var)];
            call_args.extend(arg_exprs.iter().cloned());
            extra_alts.push(FrontendAlt {
                tag,
                ctor_name: csym,
                bindings: binds,
                body: let_in(
                    &scrut_var,
                    recon,
                    app(format!("{esym}__{method}"), call_args),
                ),
            });
        }
    }

    fn add_case_class_method_alts(
        &mut self,
        receiver_class: Option<&str>,
        method: &str,
        arg_exprs: &[FrontendExpr],
        extra_alts: &mut Vec<FrontendAlt>,
    ) {
        let Some(cands) = self.case_class_by_method.get(method).cloned() else {
            return;
        };
        for (fn_sym, csym, tag, ctor_arity, method_arity) in cands {
            if method_arity != arg_exprs.len() {
                continue;
            }
            if let Some(rc) = receiver_class
                && !linearized_ancestors(&csym, &self.class_metas)
                    .iter()
                    .any(|a| a == rc)
            {
                continue;
            }
            if extra_alts.iter().any(|a| a.ctor_name == csym) {
                continue;
            }
            self.ctors.register_fixed(&csym, tag, ctor_arity);
            let binds: Vec<String> = (0..ctor_arity).map(|_| self.fresh.fresh("_cf")).collect();
            let scrut_var = self.fresh.fresh("_cscr");
            let recon = make_con(tag, csym.clone(), binds.iter().map(var).collect());
            let mut call_args = vec![var(&scrut_var)];
            call_args.extend(arg_exprs.iter().cloned());
            extra_alts.push(FrontendAlt {
                tag,
                ctor_name: csym,
                bindings: binds,
                body: let_in(&scrut_var, recon, app(fn_sym, call_args)),
            });
        }
    }

    fn lower_exprs_in_parens_value(
        &mut self,
        eip: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = self.extract_expr_in_parens_items(eip, env, scope)?;
        match items.len() {
            0 => self.reject_expr(eip),
            1 => Ok(items.into_iter().next().unwrap()),
            _ => {
                let items = items.into_iter().map(|i| i.expr).collect();
                Ok(TypedExpr::scalar(self.tuple(items)))
            }
        }
    }

    /// Whether the argument at `node` is given by name, or `Some(false)` when the callee is not
    /// known and can take it so.
    fn by_name_argument(&self, node: &CstNode) -> Option<bool> {
        self.type_table()?.by_name(place_of(node))
    }

    /// The argument at `node`, which `lower` makes: a closure that computes it when it is given by
    /// name (ADR 0298).
    fn lower_argument(
        &mut self,
        node: &CstNode,
        scope: &BTreeSet<String>,
        lower: impl FnOnce(&mut Self) -> Result<TypedExpr, String>,
    ) -> Result<TypedExpr, String> {
        match self.by_name_argument(node) {
            None => lower(self),
            Some(true) => {
                let value = self.inside(Place::Closure, lower)?;
                let closure = self.lift_closure(Vec::new(), value.expr, scope);
                Ok(TypedExpr {
                    expr: closure,
                    ..value
                })
            }
            Some(false) => {
                let at = &node.span.start;
                Ok(TypedExpr::scalar(self.stop(&format!(
                    "{}:{}: cannot determine the type for `=>`",
                    at.line, at.column
                ))))
            }
        }
    }

    /// Remember which of the parameters `vars` of `dd` hold a closure.
    fn note_by_name_params(&mut self, dd: &CstNode, vars: &[String]) {
        let Some(clauses) = dd.child_rule("DefParamClauses") else {
            return;
        };
        for (param, var) in explicit_params(clauses).into_iter().zip(vars) {
            if param.child_rule("ParamType").is_some_and(is_by_name) {
                self.by_name_vars.insert(var.clone());
            }
        }
    }

    /// The type of the field of an instance that captures `binding`.
    fn captured_type_text(&self, binding: &Binding) -> String {
        match binding {
            Binding::Val { var, .. } if self.by_name_vars.contains(var) => BY_NAME.to_owned(),
            _ => String::new(),
        }
    }

    /// The first form of the file that the inference knows to have no lowering.
    fn unsupported_form(&self) -> Option<String> {
        self.type_table()?.errors.first().cloned()
    }

    fn extract_arg_exprs(
        &mut self,
        args_node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        self.extract_arg_exprs_expected(args_node, &[], env, scope)
    }

    fn extract_arg_exprs_expected(
        &mut self,
        args_node: &CstNode,
        expected_tys: &[Ty],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        // Every kind of argument list is lowered: an unknown node is an error (ADR 0063).
        match args_node.children.iter().find(|c| !c.is_token) {
            Some(pa) if pa.kind == "ParArgumentExprs" => {
                self.extract_parens_exprs_expected(pa, expected_tys, env, scope)
            }
            Some(be) if be.kind == "BlockExpr" => {
                let arg = self.lower_argument(be, scope, |ctx| {
                    let res = ctx.lower_block_expr(be, env, scope)?;
                    let mut res = ctx.typed_node(be, res);
                    if let Some(exp) = expected_tys.first() {
                        res = ctx.maybe_wrap_sam(res, exp);
                    }
                    Ok(res)
                });
                Ok(vec![arg?])
            }
            Some(other) => Err(unsupported_expression(other)),
            None => Ok(Vec::new()),
        }
    }

    fn extract_parens_exprs_expected(
        &mut self,
        pa: &CstNode,
        expected_tys: &[Ty],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        let Some(eip) = pa.child_rule("ExprsInParens") else {
            return Ok(Vec::new());
        };
        if let Some(item) = named_argument(eip) {
            return Ok(vec![self.reject_expr(item)?]);
        }
        let mut out = Vec::new();
        for (idx, item) in eip.child_rules("ExprInParens").into_iter().enumerate() {
            let exp_ty = expected_tys.get(idx);
            out.push(self.lower_argument(item, scope, |ctx| {
                let mut te = match value_in_parens(item) {
                    Ok(value) => ctx.lower_maybe_placeholder(value, exp_ty, env, scope)?,
                    Err(item) => ctx.reject_expr(item)?,
                };
                if let Some(exp) = exp_ty {
                    te = ctx.maybe_wrap_sam(te, exp);
                }
                Ok(te)
            })?);
        }
        Ok(out)
    }

    fn maybe_wrap_sam(&mut self, te: TypedExpr, expected_ty: &Ty) -> TypedExpr {
        if te.is_fn
            && let Some((meta, sam_m)) = self.sam_info_of_ty(expected_ty)
        {
            let wrapped = self.wrap_sam_inst(&meta, &sam_m.name, sam_m.arity, te.expr);
            return TypedExpr::inst(wrapped, meta.symbol);
        }
        te
    }

    fn expected_lambda_param_tys(&self, expected_ty: Option<&Ty>) -> Vec<Ty> {
        let Some(ty) = expected_ty else {
            return Vec::new();
        };
        if let Some((meta, _)) = self.sam_info_of_ty(ty) {
            return meta
                .methods
                .iter()
                .find(|m| m.is_abstract)
                .map(|_| Vec::new())
                .unwrap_or_default();
        }
        let mut cur = ty;
        let mut params = Vec::new();
        while let Ty::Pi { dom, cod, .. } = cur {
            params.push((**dom).clone());
            cur = cod;
        }
        params
    }

    /// The `_` that make `node` a function.
    fn free_placeholders(&self, node: &CstNode) -> Vec<(usize, usize)> {
        let mut spans = Vec::new();
        if !is_underscore(node) {
            collect_direct_placeholders(node, &mut spans);
            spans.retain(|s| !self.placeholders.contains_key(s));
        }
        spans
    }

    fn lower_maybe_placeholder(
        &mut self,
        node: &CstNode,
        expected_ty: Option<&Ty>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let spans = self.free_placeholders(node);
        if spans.is_empty() {
            return match node.kind.as_str() {
                "Expr" => self.lower_expr(node, env, scope),
                "InfixExpr" => self.lower_infix_expr(node, env, scope),
                _ => self.reject_expr(node),
            };
        }
        let param_tys = self.expected_lambda_param_tys(expected_ty);
        let mut ph_vars = Vec::with_capacity(spans.len());
        let mut inserted = Vec::with_capacity(spans.len());
        let mut scope2 = scope.clone();
        for (i, span) in spans.into_iter().enumerate() {
            let pv = self.fresh.fresh(&format!("_ph{i}"));
            let pty = param_tys.get(i).cloned().unwrap_or(Ty::Undetermined);
            let pcs = ty_head_con(&pty).and_then(|h| self.resolve_class_by_parts(&[h.to_owned()]));
            self.placeholders.insert(span, (pv.clone(), pcs, pty));
            inserted.push(span);
            scope2.insert(pv.clone());
            ph_vars.push(pv);
        }
        let res = match node.kind.as_str() {
            "Expr" => self.inside(Place::Closure, |ctx| ctx.lower_expr(node, env, &scope2)),
            "InfixExpr" => self.inside(Place::Closure, |ctx| {
                ctx.lower_infix_expr(node, env, &scope2)
            }),
            _ => self.reject_expr(node),
        };
        for span in inserted {
            self.placeholders.remove(&span);
        }
        let res = res?;
        let body_ty = res.known_type();
        let (ph_vars, body) = self.untupled(node, ph_vars, res.expr);
        let fn_ty = if body_ty == Ty::Undetermined {
            Ty::Undetermined
        } else {
            Ty::arrows(vec![Ty::Undetermined; ph_vars.len()], body_ty)
        };
        Ok(TypedExpr::func(
            self.lift_closure(ph_vars, body, scope),
            fn_ty,
        ))
    }

    /// `{ case ... }`, `{ x => ... }` or `{ stats }` (ADR 0063: the lambda of a block
    /// argument takes its parameters).
    fn lower_block_expr(
        &mut self,
        be: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(cc) = be.child_rule("CaseClauses") {
            return self.lower_case_clauses_fn(cc, env, scope);
        }
        let Some(bb) = be.child_rule("BraceBlock") else {
            return self.reject_expr(be);
        };
        let blk = bb
            .child_rule("BraceStats")
            .and_then(|bs| bs.child_rule("Block"));
        let Some(ls) = bb.child_rule("LambdaStart") else {
            return match blk {
                Some(blk) => self.lower_block(blk, env, scope),
                None => Ok(TypedExpr::scalar(unit())), // default: `{}`
            };
        };
        let Some(fp) = ls.child_rule("FunParams") else {
            return self.reject_expr(ls);
        };
        if has_symbol(ls, "?=>") {
            return self.reject_expr(ls);
        }
        let mut env2 = env.clone();
        let mut scope2 = scope.clone();
        let pvars = self.bind_fun_params(fp, &mut env2, &mut scope2);
        let (body, body_ty) = match blk {
            Some(blk) => {
                let te = self.inside(Place::Closure, |ctx| ctx.lower_block(blk, &env2, &scope2))?;
                let ty = te.known_type();
                (te.expr, ty)
            }
            None => (unit(), Ty::Con("Unit".to_owned())), // default: `{ x => }`
        };
        let (pvars, body) = self.untupled(fp, pvars, body);
        let fn_ty = if body_ty == Ty::Undetermined {
            Ty::Undetermined
        } else {
            Ty::arrows(vec![Ty::Undetermined; pvars.len()], body_ty)
        };
        Ok(TypedExpr::func(
            self.lift_closure(pvars, body, scope),
            fn_ty,
        ))
    }

    /// The number of the elements of the tuple that the inference found for the parameters of the
    /// function `node`, if the function is written with other ones.
    fn tuple_at(&self, node: &CstNode) -> Option<usize> {
        let ty = self.type_table()?.get(parameters_of(node))?;
        Some(ty.spine().1.len())
    }

    /// The parameters and the body of a function that gets one tuple with the values of `params`,
    /// if the inference found that for `node`.
    fn untupled(
        &mut self,
        node: &CstNode,
        params: Vec<String>,
        body: FrontendExpr,
    ) -> (Vec<String>, FrontendExpr) {
        if self.tuple_at(node) != Some(params.len()) {
            return (params, body);
        }
        let whole = self.fresh.fresh("_tuple");
        let (tag, ctor_name) = self.tuple_con(params.len());
        let alt = FrontendAlt {
            tag,
            ctor_name,
            bindings: params,
            body,
        };
        (vec![whole.clone()], case_expr(var(whole), vec![alt], None))
    }

    fn tuple_con(&mut self, count: usize) -> (u32, String) {
        let name = format!("_Tuple{count}");
        let tag = match count {
            2 => TAG_TUPLE2,
            3 => TAG_TUPLE3,
            4 => TAG_TUPLE4,
            _ => self.ctors.get_or_register(&name, count),
        };
        (tag, name)
    }

    fn tuple(&mut self, items: Vec<FrontendExpr>) -> FrontendExpr {
        let (tag, name) = self.tuple_con(items.len());
        make_con(tag, name, items)
    }

    /// Bind the parameters of a function literal to fresh variables of the types they are given.
    fn bind_fun_params(
        &mut self,
        fp: &CstNode,
        env: &mut BTreeMap<String, Binding>,
        scope: &mut BTreeSet<String>,
    ) -> Vec<String> {
        let mut pvars = Vec::new();
        for (name, ty) in fun_params(fp) {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&name)));
            if let Some(t) = ty {
                if let Some(class) = self.resolve_type_class_sym(t) {
                    self.var_classes.insert(pv.clone(), class);
                }
                let ty = parse_scala_type(t, &self.current_type_params);
                if ty != Ty::Undetermined {
                    self.var_tys.insert(pv.clone(), ty);
                }
            }
            env.insert(
                name,
                Binding::Val {
                    var: pv.clone(),
                    is_float: ty.is_some_and(|t| is_float_type_text(&t.collect_text())),
                    is_array: false,
                },
            );
            scope.insert(pv.clone());
            pvars.push(pv);
        }
        pvars
    }

    fn extract_parens_exprs(
        &mut self,
        pa: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        if let Some(eip) = pa.child_rule("ExprsInParens") {
            if let Some(item) = named_argument(eip) {
                return Ok(vec![self.reject_expr(item)?]);
            }
            return self.extract_expr_in_parens_items(eip, env, scope);
        }
        Ok(Vec::new())
    }

    fn extract_expr_in_parens_items(
        &mut self,
        eip: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        let mut out = Vec::new();
        for item in eip.child_rules("ExprInParens") {
            out.push(
                self.lower_argument(item, scope, |ctx| match value_in_parens(item) {
                    Ok(e) if e.kind == "Expr" => ctx.lower_expr(e, env, scope),
                    Ok(inf) => ctx.lower_infix_expr(inf, env, scope),
                    Err(item) => ctx.reject_expr(item),
                })?,
            );
        }
        Ok(out)
    }

    fn lower_colon_arg(
        &mut self,
        ca: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if ca.child_rule("LambdaStart").is_some() {
            return self.reject_expr(ca);
        }
        if let Some(blk) = ca.child_rule("Block") {
            return self.lower_block(blk, env, scope);
        }
        if let Some(cc) = ca.child_rule("CaseClauses") {
            return self.lower_case_clauses_fn(cc, env, scope);
        }
        self.reject_expr(ca)
    }

    fn lower_case_clauses_fn(
        &mut self,
        cc: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let sv = self.fresh.fresh("_arg");
        let mut s2 = scope.clone();
        s2.insert(sv.clone());
        let body = self.inside(Place::Closure, |ctx| {
            ctx.lower_match_cases(&sv, cc, false, env, &s2)
        })?;
        // `{ case (a, b) => … }` as a function of two parameters.
        let (params, body) = match self.tuple_at(cc) {
            Some(count) => {
                let params: Vec<_> = (0..count).map(|_| self.fresh.fresh("_param")).collect();
                let whole = self.tuple(params.iter().map(var).collect());
                (params, let_in(sv, whole, body))
            }
            None => (vec![sv], body),
        };
        Ok(TypedExpr::func(
            self.lift_closure(params, body, scope),
            Ty::Undetermined,
        ))
    }

    fn lower_match_cases(
        &mut self,
        sv: &str,
        cc: &CstNode,
        is_written_tuple: bool,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let mut clauses = Vec::new();
        collect_list_nodes(cc, "CaseClause", "CaseMore", "CaseClauses", &mut clauses);
        let kind = Clauses::Values(is_written_tuple);
        self.lower_clauses(sv, &clauses, kind, env, scope)
    }

    fn fill_ctor_defaults(
        &mut self,
        meta: &ScalaClassMeta,
        outer_arg: Option<FrontendExpr>,
        args: Vec<FrontendExpr>,
    ) -> (Vec<(String, FrontendExpr)>, Vec<FrontendExpr>) {
        if args.len() >= meta.ctor_params.len()
            || !meta.ctor_params[args.len()..].iter().all(|p| p.has_default)
        {
            let out_args = match outer_arg {
                Some(oe) => std::iter::once(oe).chain(args).collect(),
                None => args,
            };
            return (Vec::new(), out_args);
        }
        let mut prelude =
            Vec::with_capacity(meta.ctor_params.len() + usize::from(outer_arg.is_some()));
        let outer_var = outer_arg.map(|oe| {
            let ov = self.fresh.fresh("_outer_arg");
            prelude.push((ov.clone(), oe));
            ov
        });
        let mut vars = Vec::with_capacity(meta.ctor_params.len());
        for a in args {
            let v = self.fresh.fresh("_carg");
            vars.push(v.clone());
            prelude.push((v, a));
        }
        for i in vars.len()..meta.ctor_params.len() {
            let dsym = format!("{}__default_{}", meta.symbol, i + 1);
            let mut dargs: Vec<FrontendExpr> = outer_var.iter().map(var).collect();
            dargs.extend(vars.iter().map(var));
            let call = app(dsym, dargs);
            let v = self.fresh.fresh("_cdef");
            vars.push(v.clone());
            prelude.push((v, call));
        }
        let out_args = outer_var
            .into_iter()
            .map(|ov| var(&ov))
            .chain(vars.into_iter().map(var))
            .collect();
        (prelude, out_args)
    }

    fn lower_clauses(
        &mut self,
        sv: &str,
        clauses: &[&CstNode],
        kind: Clauses,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let first = clauses.first().ok_or("no `case`")?;
        let inferred = self.matched_type(first);
        let scrutinee = TypedExpr {
            full: if inferred != Ty::Undetermined {
                inferred
            } else {
                self.var_tys.get(sv).cloned().unwrap_or(Ty::Undetermined)
            },
            ..TypedExpr::scalar(var(sv))
        };
        if kind != Clauses::Exceptions {
            for (idx, cl) in clauses.iter().enumerate() {
                if let Some((call_expr, inner_pat)) = self.value_extractor(cl, &scrutinee)? {
                    let rest = if idx + 1 < clauses.len() {
                        self.lower_clauses(sv, &clauses[idx + 1..], kind, env, scope)?
                    } else {
                        let Clauses::Values(is_written_tuple) = kind else {
                            unreachable!()
                        };
                        let matched = Matched {
                            var: sv,
                            ty: self.matched_type(first),
                            is_written_tuple,
                            at: first,
                        };
                        self.match_error(&matched, scope)
                    };
                    let fail_v = self.fresh.fresh("_ufail");
                    let fail_call = call_closure(var(&fail_v), vec![unit()]); // default: ADR 0316 zero-arg closure takes unit
                    let fail_clo = self.lift_closure(Vec::new(), rest, scope);
                    let arm =
                        self.build_case_arm_with_pat(cl, inner_pat, &scrutinee.known_type(), env)?;
                    let uv = self.fresh.fresh("_uval");
                    let mut inner_scope = scope.clone();
                    inner_scope.insert(uv.clone());
                    inner_scope.insert(fail_v.clone());
                    let empty_pat_env = BTreeMap::new();
                    let inner_body = compile_pat_arms_or(
                        &uv,
                        vec![arm],
                        fail_call.clone(),
                        &empty_pat_env,
                        &inner_scope,
                        &mut self.fresh,
                    );
                    self.drain_arms()?;
                    let ext_expr = case_expr(
                        call_expr,
                        vec![
                            FrontendAlt {
                                tag: TAG_SOME,
                                ctor_name: "Some".to_owned(),
                                bindings: vec![uv],
                                body: inner_body,
                            },
                            FrontendAlt {
                                tag: TAG_NONE,
                                ctor_name: "None".to_owned(),
                                bindings: Vec::new(),
                                body: fail_call,
                            },
                        ],
                        None,
                    );
                    let ext_with_fail = let_in(fail_v, fail_clo, ext_expr);
                    if idx == 0 {
                        return Ok(ext_with_fail);
                    }
                    let mut prefix_arms = Vec::with_capacity(idx);
                    for pcl in &clauses[..idx] {
                        let bex = self.boolean_extractor(pcl, &scrutinee)?;
                        prefix_arms.push(self.build_case_arm(
                            pcl,
                            false,
                            &scrutinee.known_type(),
                            env,
                            bex,
                        )?);
                    }
                    let e = compile_pat_arms_or(
                        sv,
                        prefix_arms,
                        ext_with_fail,
                        &empty_pat_env,
                        scope,
                        &mut self.fresh,
                    );
                    self.drain_arms()?;
                    return Ok(e);
                }
                if self.boolean_extractor(cl, &scrutinee)?.is_none()
                    && let Some(pn) = cl.child_rule("Pattern")
                {
                    let mut pending = Vec::new();
                    let outer_pat = self.lower_pattern_with(pn, env, &mut pending)?;
                    if !pending.is_empty() {
                        let rest = if idx + 1 < clauses.len() {
                            self.lower_clauses(sv, &clauses[idx + 1..], kind, env, scope)?
                        } else {
                            let Clauses::Values(is_written_tuple) = kind else {
                                unreachable!()
                            };
                            let matched = Matched {
                                var: sv,
                                ty: self.matched_type(first),
                                is_written_tuple,
                                at: first,
                            };
                            self.match_error(&matched, scope)
                        };
                        let fail_v = self.fresh.fresh("_ufail");
                        let fail_call = call_closure(var(&fail_v), vec![unit()]); // default: ADR 0316 zero-arg closure takes unit
                        let fail_clo = self.lift_closure(Vec::new(), rest, scope);
                        let mut outer_scope = scope.clone();
                        outer_scope.insert(fail_v.clone());
                        let mut classes = Vec::new();
                        self.typed_pattern_vars(pn, &mut classes);
                        let mut pat_tys = BTreeMap::new();
                        self.collect_pat_var_tys(&outer_pat, &scrutinee.known_type(), &mut pat_tys);
                        let clause_c = (*cl).clone();
                        let outer_env = env.clone();
                        let mut sub = self.snapshot();
                        let fail_call_arm = fail_call.clone();
                        let outer_arm: PatArm<'_> = (
                            outer_pat,
                            None,
                            Box::new(move |p_env, p_scope, fr| {
                                sub.fresh = fr.clone();
                                let mut env2 = with_pattern_vars(outer_env, p_env);
                                sub.note_pattern_classes(&classes, p_env);
                                sub.apply_pat_var_tys(&pat_tys, p_env, &mut env2);
                                let res = sub.lower_pending_extractors(
                                    &pending,
                                    &env2,
                                    p_scope,
                                    &fail_call_arm,
                                    &clause_c,
                                    &classes,
                                );
                                sub.finish_arm(fr, res, unit()) // default: after an error
                            }),
                        );
                        let empty_pat_env = BTreeMap::new();
                        let outer_match = compile_pat_arms_or(
                            sv,
                            vec![outer_arm],
                            fail_call,
                            &empty_pat_env,
                            &outer_scope,
                            &mut self.fresh,
                        );
                        self.drain_arms()?;
                        let ext_with_fail = let_in(fail_v, fail_clo, outer_match);
                        if idx == 0 {
                            return Ok(ext_with_fail);
                        }
                        let mut prefix_arms = Vec::with_capacity(idx);
                        for pcl in &clauses[..idx] {
                            let bex = self.boolean_extractor(pcl, &scrutinee)?;
                            prefix_arms.push(self.build_case_arm(
                                pcl,
                                false,
                                &scrutinee.known_type(),
                                env,
                                bex,
                            )?);
                        }
                        let e = compile_pat_arms_or(
                            sv,
                            prefix_arms,
                            ext_with_fail,
                            &empty_pat_env,
                            scope,
                            &mut self.fresh,
                        );
                        self.drain_arms()?;
                        return Ok(e);
                    }
                }
            }
        }
        let mut arms = Vec::with_capacity(clauses.len());
        for cl in clauses {
            let extractor = if kind == Clauses::Exceptions {
                None
            } else {
                self.boolean_extractor(cl, &scrutinee)?
            };
            arms.push(self.build_case_arm(
                cl,
                kind == Clauses::Exceptions,
                &scrutinee.known_type(),
                env,
                extractor,
            )?);
        }
        let fail = match kind {
            // An exception that no `case` matches goes on.
            Clauses::Exceptions => throw_expr(var(sv)),
            Clauses::Values(is_written_tuple) => {
                let matched = Matched {
                    var: sv,
                    ty: self.matched_type(first),
                    is_written_tuple,
                    at: first,
                };
                self.match_error(&matched, scope)
            }
        };
        let empty_pat_env = BTreeMap::new();
        let e = compile_pat_arms_or(sv, arms, fail, &empty_pat_env, scope, &mut self.fresh);
        self.drain_arms()?;
        Ok(e)
    }

    fn value_extractor(
        &mut self,
        clause: &CstNode,
        scrutinee: &TypedExpr,
    ) -> Result<Option<(FrontendExpr, Pat)>, String> {
        let Some(ip) = clause.child_rule("Pattern").and_then(|p| {
            let alternatives = p.child_rules("Pattern1");
            let [alternative] = alternatives.as_slice() else {
                return None;
            };
            let p2 = alternative.child_rule("Pattern2")?;
            if p2.has_token("@") {
                return None;
            }
            p2.child_rule("InfixPattern")
        }) else {
            return Ok(None);
        };
        let patterns = ip.child_rules("SimplePattern");
        let [simple] = patterns.as_slice() else {
            return Ok(None);
        };
        let Some(arguments) = simple.child_rule("ArgumentPatterns") else {
            return Ok(None);
        };
        let Some(ps) = arguments.child_rule("Patterns") else {
            return Ok(None);
        };
        let Some(reference) = simple.child_rule("SimplePattern1") else {
            return Ok(None);
        };
        let Some(id) = reference
            .child_rule("SimpleRef")
            .and_then(|r| r.child_rule("Id"))
        else {
            return Ok(None);
        };
        let mut parts = vec![node_id_text(id)];
        parts.extend(reference.child_rules("Id").into_iter().map(node_id_text));
        if parts.len() == 1 && parts[0] == "Some" {
            return Ok(None);
        }
        if self.resolve_ctor(&parts, reference)?.is_some() {
            return Ok(None);
        }
        let mut unapply_parts = parts;
        unapply_parts.push("unapply".to_owned());
        let Some((first, used)) = self.resolve_qualified(&unapply_parts, any_kind) else {
            return Ok(None);
        };
        if used != unapply_parts.len() {
            return Ok(None);
        }
        let args = [scrutinee.clone()];
        let selected = self.select_module_overload(&first, &args, None, reference)?;
        let selected = selected.as_ref().unwrap_or(&first);
        let is_option_ret = self.def_sigs.get(&selected.symbol).is_some_and(|sig| {
            sig.explicit_params.len() == 1
                && matches!(
                    sig.return_ty.head_con(),
                    Some("Some" | "scala.Some" | "Option" | "scala.Option")
                )
        });
        if !is_option_ret {
            return Ok(None);
        }
        let arg_pats: Vec<Pat> = ps
            .child_rules("PatternItem")
            .into_iter()
            .map(|pi| self.lower_pattern_item(pi))
            .collect::<Result<Vec<_>, _>>()?;
        let inner_pat = match arg_pats.len() {
            0 => Pat::Wild, // default: empty pattern list discards extracted value
            1 => arg_pats.into_iter().next().unwrap(),
            n => {
                let (tag, cname) = match n {
                    2 => (TAG_TUPLE2, "_Tuple2"),
                    3 => (TAG_TUPLE3, "_Tuple3"),
                    4 => (TAG_TUPLE4, "_Tuple4"),
                    k => {
                        let nm = format!("_Tuple{k}");
                        let t = self.ctors.get_or_register(&nm, k);
                        let call = self.apply_resolved_checked(
                            selected,
                            args.to_vec(),
                            false,
                            Some(reference),
                        )?;
                        return Ok(Some((
                            call.expr,
                            Pat::Con {
                                ctor: nm,
                                tag: t,
                                args: arg_pats,
                            },
                        )));
                    }
                };
                Pat::Con {
                    ctor: cname.to_owned(),
                    tag,
                    args: arg_pats,
                }
            }
        };
        let call = self.apply_resolved_checked(selected, args.to_vec(), false, Some(reference))?;
        Ok(Some((call.expr, inner_pat)))
    }

    fn build_case_arm_with_pat(
        &mut self,
        cl: &CstNode,
        pat: Pat,
        scrutinee_ty: &Ty,
        env: &BTreeMap<String, Binding>,
    ) -> Result<PatArm<'static>, String> {
        let mut classes = Vec::new();
        if let Some(pn) = cl.child_rule("Pattern") {
            self.typed_pattern_vars(pn, &mut classes);
        }
        let mut pat_tys = BTreeMap::new();
        self.collect_pat_var_tys(&pat, scrutinee_ty, &mut pat_tys);
        let clause = cl.clone();
        let cb_cloned = cl.child_rule("CaseBody").cloned();
        let body_cloned = cl.child_rule("Body").cloned();
        let outer_env = env.clone();
        let tmpl = self.snapshot();
        let guard_node = cl
            .child_rule("Guard")
            .and_then(|g| g.child_rule("PostfixExpr"))
            .cloned();
        let guard_cb = guard_node.map(|gn| {
            let oe = outer_env.clone();
            let classes = classes.clone();
            let pat_tys = pat_tys.clone();
            let tmpl2 = tmpl.snapshot();
            Box::new(
                move |p_env: &BTreeMap<String, String>,
                      p_scope: &BTreeSet<String>,
                      fr: &mut Fresh| {
                    let mut sub = LowerCtx {
                        fresh: fr.clone(),
                        ..tmpl2
                    };
                    let mut env2 = with_pattern_vars(oe, p_env);
                    sub.note_pattern_classes(&classes, p_env);
                    sub.apply_pat_var_tys(&pat_tys, p_env, &mut env2);
                    let res = sub.lower_postfix_expr(&gn, &env2, p_scope).map(|t| t.expr);
                    sub.finish_arm(fr, res, bool_lit(false)) // default: after an error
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
        Ok((
            pat,
            guard_cb,
            Box::new(move |p_env, p_scope, fr| {
                let mut sub = LowerCtx {
                    fresh: fr.clone(),
                    ..tmpl
                };
                let mut env2 = with_pattern_vars(outer_env, p_env);
                sub.note_pattern_classes(&classes, p_env);
                sub.apply_pat_var_tys(&pat_tys, p_env, &mut env2);
                let res = if let Some(ref cb) = cb_cloned {
                    let mut all_stats = Vec::new();
                    if let Some(ib) = cb.child_rule("IndentBlock")
                        && let Some(blk) = ib.child_rule("Block")
                    {
                        collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut all_stats);
                    }
                    if let Some(blk) = cb.child_rule("Block") {
                        collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut all_stats);
                    }
                    if all_stats.is_empty() {
                        Ok(TypedExpr::scalar(unit())) // default: `case p =>`
                    } else {
                        sub.lower_block_stats(&all_stats, &env2, p_scope)
                    }
                    .map(|t| sub.changed_at(cb, t).expr)
                } else if let Some(ref bn) = body_cloned {
                    sub.lower_body(bn, &env2, p_scope).map(|t| t.expr)
                } else {
                    sub.reject_expr(&clause).map(|t| t.expr)
                };
                sub.finish_arm(fr, res, unit()) // default: after an error
            }),
        ))
    }

    fn boolean_extractor(
        &mut self,
        clause: &CstNode,
        scrutinee: &TypedExpr,
    ) -> Result<Option<FrontendExpr>, String> {
        let Some(ip) = clause.child_rule("Pattern").and_then(|p| {
            let alternatives = p.child_rules("Pattern1");
            let [alternative] = alternatives.as_slice() else {
                return None;
            };
            let p2 = alternative.child_rule("Pattern2")?;
            if p2.has_token("@") {
                return None;
            }
            p2.child_rule("InfixPattern")
        }) else {
            return Ok(None);
        };
        let patterns = ip.child_rules("SimplePattern");
        let [simple] = patterns.as_slice() else {
            return Ok(None);
        };
        let Some(arguments) = simple.child_rule("ArgumentPatterns") else {
            return Ok(None);
        };
        if arguments.child_rule("Patterns").is_some() {
            return Ok(None);
        }
        let Some(reference) = simple.child_rule("SimplePattern1") else {
            return Ok(None);
        };
        let Some(id) = reference
            .child_rule("SimpleRef")
            .and_then(|r| r.child_rule("Id"))
        else {
            return Ok(None);
        };
        let mut parts = vec![node_id_text(id)];
        parts.extend(reference.child_rules("Id").into_iter().map(node_id_text));
        parts.push("unapply".to_owned());
        let Some((first, used)) = self.resolve_qualified(&parts, any_kind) else {
            return Ok(None);
        };
        if used != parts.len() {
            return Ok(None);
        }
        let args = [scrutinee.clone()];
        let selected = self.select_module_overload(&first, &args, None, reference)?;
        let selected = selected.as_ref().unwrap_or(&first);
        if !self.def_sigs.get(&selected.symbol).is_some_and(|sig| {
            sig.explicit_params.len() == 1 && sig.return_ty == Ty::con("Boolean")
        }) {
            return self.reject_pattern(simple).map(|_| None);
        }
        self.apply_resolved_checked(selected, args.to_vec(), false, Some(reference))
            .map(|result| Some(result.expr))
    }

    fn build_case_arm(
        &mut self,
        cl: &CstNode,
        catch: bool,
        scrutinee_ty: &Ty,
        env: &BTreeMap<String, Binding>,
        extractor: Option<FrontendExpr>,
    ) -> Result<PatArm<'static>, String> {
        let pat = match cl.child_rule("Pattern") {
            _ if extractor.is_some() => Pat::Wild, // default: the Boolean extractor runs in the arm guard
            Some(pn) => match all_exceptions_pattern(pn).filter(|_| catch) {
                Some(pat) => pat,
                None => self.lower_pattern(pn)?,
            },
            None => self.reject_pattern(cl)?,
        };
        let mut classes = Vec::new();
        if let Some(pn) = cl.child_rule("Pattern") {
            self.typed_pattern_vars(pn, &mut classes);
        }
        if catch && let Pat::Var(name) = &pat {
            classes.push((name.clone(), "scala__Throwable".to_owned()));
        }
        let mut pat_tys = BTreeMap::new();
        self.collect_pat_var_tys(&pat, scrutinee_ty, &mut pat_tys);
        let clause = cl.clone();
        let cb_cloned = cl.child_rule("CaseBody").cloned();
        let body_cloned = cl.child_rule("Body").cloned();
        let outer_env = env.clone();
        let tmpl = self.snapshot();

        let guard_node = cl
            .child_rule("Guard")
            .and_then(|g| g.child_rule("PostfixExpr"))
            .cloned();

        let guard_cb = (guard_node.is_some() || extractor.is_some()).then(|| {
            let oe = outer_env.clone();
            let classes = classes.clone();
            let pat_tys = pat_tys.clone();
            let tmpl2 = tmpl.snapshot();
            Box::new(
                move |p_env: &BTreeMap<String, String>,
                      p_scope: &BTreeSet<String>,
                      fr: &mut Fresh| {
                    let mut sub = LowerCtx {
                        fresh: fr.clone(),
                        ..tmpl2
                    };
                    let mut env2 = with_pattern_vars(oe, p_env);
                    sub.note_pattern_classes(&classes, p_env);
                    sub.apply_pat_var_tys(&pat_tys, p_env, &mut env2);
                    let res = guard_node.as_ref().map_or(Ok(bool_lit(true)), |gn| {
                        sub.lower_postfix_expr(gn, &env2, p_scope).map(|t| t.expr)
                    });
                    let res = res.map(|guard| match extractor {
                        Some(test) => if_else(test, guard, bool_lit(false)), // default: fail the arm when the extractor returns false
                        None => guard,
                    });
                    sub.finish_arm(fr, res, bool_lit(false)) // default: after an error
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

        Ok((
            pat,
            guard_cb,
            Box::new(move |p_env, p_scope, fr| {
                let mut sub = LowerCtx {
                    fresh: fr.clone(),
                    ..tmpl
                };
                let mut env2 = with_pattern_vars(outer_env, p_env);
                sub.note_pattern_classes(&classes, p_env);
                sub.apply_pat_var_tys(&pat_tys, p_env, &mut env2);
                let res = if let Some(ref cb) = cb_cloned {
                    let mut all_stats = Vec::new();
                    if let Some(ib) = cb.child_rule("IndentBlock")
                        && let Some(blk) = ib.child_rule("Block")
                    {
                        collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut all_stats);
                    }
                    if let Some(blk) = cb.child_rule("Block") {
                        collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut all_stats);
                    }
                    if all_stats.is_empty() {
                        Ok(TypedExpr::scalar(unit())) // default: `case p =>`
                    } else {
                        sub.lower_block_stats(&all_stats, &env2, p_scope)
                    }
                    .map(|t| sub.changed_at(cb, t).expr)
                } else if let Some(ref bn) = body_cloned {
                    sub.lower_body(bn, &env2, p_scope).map(|t| t.expr)
                } else {
                    sub.reject_expr(&clause).map(|t| t.expr)
                };
                sub.finish_arm(fr, res, unit()) // default: after an error
            }),
        ))
    }

    fn apply_pat_var_tys(
        &mut self,
        pat_tys: &BTreeMap<String, Ty>,
        p_env: &BTreeMap<String, String>,
        env: &mut BTreeMap<String, Binding>,
    ) {
        for (raw, pv) in p_env {
            let Some(vty) = pat_tys.get(raw) else {
                continue;
            };
            if *vty == Ty::Undetermined {
                continue;
            }
            self.var_tys.insert(pv.clone(), vty.clone());
            let hc = vty.head_con().unwrap_or_default();
            let is_float = is_float_type_text(hc);
            let is_array = hc == "Array";
            if !hc.is_empty()
                && !is_primitive_type(vty)
                && let Some(cs) = self.resolve_class_by_parts(&[hc.to_owned()])
            {
                self.var_classes.insert(pv.clone(), cs);
            }
            env.insert(
                raw.clone(),
                Binding::Val {
                    var: pv.clone(),
                    is_float,
                    is_array,
                },
            );
        }
    }

    fn lower_pending_extractors(
        &mut self,
        pending: &[PendingExtractor],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        fail_call: &FrontendExpr,
        clause: &CstNode,
        classes: &[(String, String)],
    ) -> Result<FrontendExpr, String> {
        if let Some((ext, rest)) = pending.split_first() {
            let ev_var = match env.get(&ext.var_name) {
                Some(Binding::Val { var: v, .. }) => v.clone(),
                _ => return Err("missing extractor binding".to_owned()),
            };
            let opt_expr = match &ext.target {
                ExtractorTarget::ModuleFn(selected) => {
                    self.apply_resolved_checked(
                        selected,
                        vec![TypedExpr::scalar(var(&ev_var))],
                        false,
                        Some(clause),
                    )?
                    .expr
                }
                ExtractorTarget::ValueMethod {
                    parts,
                    class_sym,
                    method,
                } => {
                    let recv = self.lower_name_value(parts, &[], env, clause)?;
                    app(
                        format!("{class_sym}__{method}"),
                        vec![recv.expr, var(&ev_var)],
                    )
                }
            };
            let inner_pat = if ext.is_seq {
                let mut cur = Pat::Con {
                    ctor: "Nil".to_owned(),
                    tag: TAG_NIL,
                    args: Vec::new(),
                };
                for p in ext.arg_pats.iter().rev() {
                    cur = Pat::Con {
                        ctor: "_Cons".to_owned(),
                        tag: TAG_CONS,
                        args: vec![p.clone(), cur],
                    };
                }
                cur
            } else {
                match ext.arg_pats.len() {
                    0 => Pat::Wild, // default: empty extractor pattern list discards extracted value
                    1 => ext.arg_pats[0].clone(),
                    n => {
                        let (tag, cname) = match n {
                            2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
                            3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
                            4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
                            k => {
                                let nm = format!("_Tuple{k}");
                                let t = self.ctors.get_or_register(&nm, k);
                                (t, nm)
                            }
                        };
                        Pat::Con {
                            ctor: cname,
                            tag,
                            args: ext.arg_pats.clone(),
                        }
                    }
                }
            };
            let inner_ty = if ext.is_seq {
                Ty::app(Ty::Con("List".to_owned()), ext.elem_ty.clone())
            } else {
                ext.elem_ty.clone()
            };
            let mut pat_tys = BTreeMap::new();
            self.collect_pat_var_tys(&inner_pat, &inner_ty, &mut pat_tys);
            let uv = self.fresh.fresh("_uval");
            let mut inner_scope = scope.clone();
            inner_scope.insert(uv.clone());
            let rest_owned: Vec<PendingExtractor> = rest.to_vec();
            let env_c = env.clone();
            let fail_c = fail_call.clone();
            let clause_c = clause.clone();
            let classes_c = classes.to_vec();
            let mut sub = self.snapshot();
            let inner_arm: PatArm<'_> = (
                inner_pat,
                None,
                Box::new(move |pat_env, pat_scope, fr| {
                    sub.fresh = fr.clone();
                    let mut env2 = with_pattern_vars(env_c, pat_env);
                    sub.note_pattern_classes(&classes_c, pat_env);
                    sub.apply_pat_var_tys(&pat_tys, pat_env, &mut env2);
                    let res = sub.lower_pending_extractors(
                        &rest_owned,
                        &env2,
                        pat_scope,
                        &fail_c,
                        &clause_c,
                        &classes_c,
                    );
                    sub.finish_arm(fr, res, unit()) // default: after an error
                }),
            );
            let empty_pat_env = BTreeMap::new();
            let inner_body = compile_pat_arms_or(
                &uv,
                vec![inner_arm],
                fail_call.clone(),
                &empty_pat_env,
                &inner_scope,
                &mut self.fresh,
            );
            return Ok(case_expr(
                opt_expr,
                vec![
                    FrontendAlt {
                        tag: TAG_SOME,
                        ctor_name: "Some".to_owned(),
                        bindings: vec![uv],
                        body: inner_body,
                    },
                    FrontendAlt {
                        tag: TAG_NONE,
                        ctor_name: "None".to_owned(),
                        bindings: Vec::new(),
                        body: fail_call.clone(),
                    },
                ],
                None,
            ));
        }

        let body_res = if let Some(cb) = clause.child_rule("CaseBody") {
            let mut all_stats = Vec::new();
            if let Some(ib) = cb.child_rule("IndentBlock")
                && let Some(blk) = ib.child_rule("Block")
            {
                collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut all_stats);
            }
            if let Some(blk) = cb.child_rule("Block") {
                collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut all_stats);
            }
            if all_stats.is_empty() {
                TypedExpr::scalar(unit()) // default: `case p =>`
            } else {
                let t = self.lower_block_stats(&all_stats, env, scope)?;
                self.changed_at(cb, t)
            }
        } else if let Some(bn) = clause.child_rule("Body") {
            self.lower_body(bn, env, scope)?
        } else {
            self.reject_expr(clause)?
        };
        if let Some(gn) = clause
            .child_rule("Guard")
            .and_then(|g| g.child_rule("PostfixExpr"))
        {
            let guard_e = self.lower_postfix_expr(gn, env, scope)?.expr;
            Ok(if_else(guard_e, body_res.expr, fail_call.clone()))
        } else {
            Ok(body_res.expr)
        }
    }

    fn resolve_extractor(
        &self,
        parts: &[String],
        env: &BTreeMap<String, Binding>,
        reference: &CstNode,
    ) -> Result<Option<(ExtractorTarget, bool, Ty)>, String> {
        let check_class = |csym: &str| -> Option<(ExtractorTarget, bool, Ty)> {
            let meta = self.class_metas.get(csym)?;
            for (method, is_seq) in [("unapplySeq", true), ("unapply", false)] {
                if let Some(m) = meta
                    .methods
                    .iter()
                    .find(|m| m.name == method && !m.is_abstract)
                {
                    let ret = crate::typeck::parse_type_text(&m.ret_ty, &BTreeSet::new());
                    let (oh, oargs) = ret.spine();
                    if oh.head_con() == Some("Option") && oargs.len() == 1 {
                        let elem_ty = if is_seq {
                            let (lh, largs) = oargs[0].spine();
                            if lh.head_con() == Some("List") && largs.len() == 1 {
                                largs[0].clone()
                            } else {
                                Ty::Undetermined
                            }
                        } else {
                            oargs[0].clone()
                        };
                        return Some((
                            ExtractorTarget::ValueMethod {
                                parts: parts.to_vec(),
                                class_sym: csym.to_owned(),
                                method: method.to_owned(),
                            },
                            is_seq,
                            elem_ty,
                        ));
                    }
                }
            }
            None
        };
        // Local value with `unapplySeq` / `unapply` (e.g. `val reg = "...".r; case reg(a, b) =>`)
        if let [local_name] = parts
            && let Some(Binding::Val { var, .. }) = env.get(local_name)
            && let Some(csym) = self.var_classes.get(var)
            && let Some(found) = check_class(csym)
        {
            return Ok(Some(found));
        }
        // Module-level `val` of a class with `unapplySeq` / `unapply`
        let mod_val = if parts.len() == 1 {
            self.resolve_name(&parts[0], is_value_kind, reference)?
        } else {
            self.resolve_qualified(parts, is_value_kind)
                .filter(|(_, used)| *used == parts.len())
                .map(|(n, _)| n)
        };
        if let Some(n) = mod_val
            && let Some(csym) = self.fn_ret_class.get(&n.symbol).cloned().or_else(|| {
                self.def_sigs
                    .get(&n.symbol)
                    .and_then(|s| ty_head_con(&s.return_ty))
                    .and_then(|hc| self.resolve_class_by_parts(&[hc.to_owned()]))
            })
            && let Some(found) = check_class(&csym)
        {
            return Ok(Some(found));
        }
        // Module `M.unapply` / `M.unapplySeq`
        for (method, is_seq) in [("unapply", false), ("unapplySeq", true)] {
            let mut u_parts = parts.to_vec();
            u_parts.push(method.to_owned());
            if let Some((first, used)) = self.resolve_qualified(&u_parts, any_kind)
                && used == u_parts.len()
            {
                let args = [TypedExpr::scalar(unit())]; // default: arity probe for extractor overload
                let Ok(selected) = self.select_module_overload(&first, &args, None, reference)
                else {
                    continue;
                };
                let selected = selected.unwrap_or(first);
                if let Some(sig) = self.def_sigs.get(&selected.symbol)
                    && sig.explicit_params.len() == 1
                    && matches!(
                        sig.return_ty.head_con(),
                        Some("Some" | "scala.Some" | "Option" | "scala.Option")
                    )
                {
                    let elem_ty = if is_seq {
                        let (_, oargs) = sig.return_ty.spine();
                        oargs
                            .first()
                            .and_then(|lt| {
                                let (lh, largs) = lt.spine();
                                (lh.head_con() == Some("List") && largs.len() == 1)
                                    .then(|| largs[0].clone())
                            })
                            .unwrap_or(Ty::Undetermined)
                    } else {
                        sig.return_ty
                            .spine()
                            .1
                            .into_iter()
                            .next()
                            .cloned()
                            .unwrap_or(Ty::Undetermined)
                    };
                    return Ok(Some((ExtractorTarget::ModuleFn(selected), is_seq, elem_ty)));
                }
            }
        }
        Ok(None)
    }

    fn lower_pattern(&mut self, pn: &CstNode) -> Result<Pat, String> {
        let empty = BTreeMap::new();
        let mut pending = Vec::new();
        self.lower_pattern_with(pn, &empty, &mut pending)
    }

    fn lower_pattern_with(
        &mut self,
        pn: &CstNode,
        env: &BTreeMap<String, Binding>,
        pending: &mut Vec<PendingExtractor>,
    ) -> Result<Pat, String> {
        let mut alts = pn
            .child_rules("Pattern1")
            .into_iter()
            .map(|p1| self.lower_pattern1_with(p1, env, pending));
        let Some(first) = alts.next() else {
            return self.reject_pattern(pn);
        };
        alts.try_fold(first?, |acc, next| {
            Ok(Pat::Or(Box::new(acc), Box::new(next?)))
        })
    }

    fn note_pattern_classes(
        &mut self,
        classes: &[(String, String)],
        vars: &BTreeMap<String, String>,
    ) {
        for (name, class) in classes {
            if let Some(v) = vars.get(name) {
                self.var_classes.insert(v.clone(), class.clone());
            }
        }
    }

    fn lower_pattern1_with(
        &mut self,
        p1: &CstNode,
        env: &BTreeMap<String, Binding>,
        pending: &mut Vec<PendingExtractor>,
    ) -> Result<Pat, String> {
        let pat = match (p1.child_rule("RefinedType"), p1.child_rule("Pattern2")) {
            (Some(ty), _) => self.lower_typed_pattern(p1, ty)?,
            (None, Some(p2)) => Some(self.lower_pattern2_with(p2, env, pending)?),
            (None, None) => None,
        };
        match pat {
            Some(pat) => Ok(pat),
            None => self.reject_pattern(p1),
        }
    }

    fn lower_pattern2_with(
        &mut self,
        p2: &CstNode,
        env: &BTreeMap<String, Binding>,
        pending: &mut Vec<PendingExtractor>,
    ) -> Result<Pat, String> {
        let ip = p2
            .child_rule("InfixPattern")
            .ok_or("Pattern2 missing InfixPattern")?;
        let inner = self.lower_infix_pattern_with(ip, env, pending)?;
        if p2.has_token("@")
            && let Some(id_n) = p2.child_rule("Id")
        {
            return Ok(Pat::As(node_id_text(id_n), Box::new(inner)));
        }
        Ok(inner)
    }

    fn lower_infix_pattern_with(
        &mut self,
        ip: &CstNode,
        env: &BTreeMap<String, Binding>,
        pending: &mut Vec<PendingExtractor>,
    ) -> Result<Pat, String> {
        let sps = ip.child_rules("SimplePattern");
        let ops = ip.child_rules("InfixOp");
        if sps.len() != ops.len() + 1 || ops.iter().any(|op| op.collect_text().trim() != "::") {
            return self.reject_pattern(ip);
        }
        let mut pats: Vec<Pat> = sps
            .into_iter()
            .map(|sp| self.lower_simple_pattern_with(sp, env, pending))
            .collect::<Result<Vec<_>, _>>()?;
        // Infix pattern like `q :: rest` (right-associative `::`)
        let Some(mut cur) = pats.pop() else {
            return self.reject_pattern(ip);
        };
        while let Some(lhs) = pats.pop() {
            cur = Pat::Con {
                ctor: "_Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![lhs, cur],
            };
        }
        if !ops.is_empty()
            && let Some(ty) = self.unboxed_type(ip)
        {
            return Ok(self.unboxed_pattern(ip, &ty, cur));
        }
        Ok(cur)
    }

    fn lower_simple_pattern_with(
        &mut self,
        sp: &CstNode,
        env: &BTreeMap<String, Binding>,
        pending: &mut Vec<PendingExtractor>,
    ) -> Result<Pat, String> {
        if sp.has_token("_") {
            return Ok(Pat::Wild); // default: `_`
        }
        if let Some(ty) = self.unboxed_type(sp) {
            if ty == Ty::Undetermined {
                return self.reject_pattern(sp);
            }
            let inner = self.lower_plain_pattern_with(sp, env, pending)?;
            return Ok(self.unboxed_pattern(sp, &ty, inner));
        }
        self.lower_plain_pattern_with(sp, env, pending)
    }

    fn lower_pattern2(&mut self, p2: &CstNode) -> Result<Pat, String> {
        let empty = BTreeMap::new();
        let mut pending = Vec::new();
        self.lower_pattern2_with(p2, &empty, &mut pending)
    }

    fn lower_plain_pattern_with(
        &mut self,
        sp: &CstNode,
        env: &BTreeMap<String, Binding>,
        pending: &mut Vec<PendingExtractor>,
    ) -> Result<Pat, String> {
        if let Some(lit) = sp.child_rule("Literal") {
            if lit.child_rule("InterpolatedString").is_some() {
                return self.reject_pattern(lit);
            }
            let te = lower_literal(lit)?;
            if let Some(ty) = self.compared_type(lit) {
                return Ok(self.equal_pattern(&ty, te));
            }
            return match &te.expr {
                // An integer literal in a pattern for a `Double`.
                FrontendExpr::IntLit(n) if self.is_converted(lit) => Ok(Pat::Float(*n as f64)),
                FrontendExpr::IntLit(n) => Ok(Pat::Int(*n)),
                FrontendExpr::BoolLit(b) => Ok(Pat::Bool(*b)),
                // The value can be `null`.
                FrontendExpr::StrLit(_) => Ok(self.string_pattern(te.expr)),
                FrontendExpr::FloatLit(x) => Ok(Pat::Float(*x)),
                _ => self.reject_pattern(lit),
            };
        }
        if has_symbol(sp, "(") {
            if let Some(tps) = sp.child_rule("TuplePatterns") {
                let items: Vec<Pat> = tps
                    .child_rules("TuplePattern")
                    .into_iter()
                    .map(|tp| self.lower_pattern_item_with(tp, env, pending))
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(match items.len() {
                    0 => return self.reject_pattern(tps),
                    1 => items.into_iter().next().unwrap(),
                    n => {
                        let (tag, cname) = match n {
                            2 => (TAG_TUPLE2, "_Tuple2"),
                            3 => (TAG_TUPLE3, "_Tuple3"),
                            4 => (TAG_TUPLE4, "_Tuple4"),
                            k => {
                                let nm = format!("_Tuple{k}");
                                let t = self.ctors.get_or_register(&nm, k);
                                return Ok(Pat::Con {
                                    ctor: nm,
                                    tag: t,
                                    args: items,
                                });
                            }
                        };
                        Pat::Con {
                            ctor: cname.to_owned(),
                            tag,
                            args: items,
                        }
                    }
                });
            }
            return Ok(Pat::Wild); // default: `()` is the only value of its type
        }
        if let Some(sp1) = sp.child_rule("SimplePattern1") {
            // `` `x` `` compares with the value of `x`; `C.this` is no pattern.
            if sp1.collect_text().contains('`')
                || sp1
                    .child_rule("SimpleRef")
                    .is_none_or(|sr| has_kw(sr, "this") || has_kw(sr, "super"))
                || sp1
                    .child_rule("SimpleRef")
                    .is_some_and(|sr| qualified_this(sr).is_some())
            {
                return self.reject_pattern(sp);
            }
            let mut parts = Vec::new();
            if let Some(sr) = sp1.child_rule("SimpleRef")
                && let Some(id) = sr.child_rule("Id")
            {
                parts.push(node_id_text(id));
            }
            for id in sp1.child_rules("Id") {
                parts.push(node_id_text(id));
            }
            let has_args = sp.child_rule("ArgumentPatterns").is_some();
            if parts.len() == 1 && !has_args {
                let name = &parts[0];
                if name == "Nil" {
                    return Ok(Pat::Con {
                        ctor: "Nil".to_owned(),
                        tag: TAG_NIL,
                        args: Vec::new(),
                    });
                }
                if name == "None" {
                    return Ok(Pat::Con {
                        ctor: "None".to_owned(),
                        tag: TAG_NONE,
                        args: Vec::new(),
                    });
                }
                if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    return Ok(Pat::Var(name.clone()));
                }
            }
            let ext_spec = if has_args
                && !(parts.len() == 1 && parts[0] == "Some")
                && !matches!(
                    parts
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .as_slice(),
                    ["List"] | ["scala", "List"] | ["scala", "collection", "immutable", "List"]
                )
                && self.resolve_ctor(&parts, sp1)?.is_none()
            {
                self.resolve_extractor(&parts, env, sp1)?
            } else {
                None
            };
            if let Some((target, is_seq, elem_ty)) = ext_spec {
                let ev = self.fresh.fresh("_ext");
                let idx = pending.len();
                pending.push(PendingExtractor {
                    var_name: ev.clone(),
                    target,
                    is_seq,
                    arg_pats: Vec::new(),
                    elem_ty,
                });
                let arg_pats: Vec<Pat> = if let Some(ap) = sp.child_rule("ArgumentPatterns")
                    && let Some(ps) = ap.child_rule("Patterns")
                {
                    ps.child_rules("PatternItem")
                        .into_iter()
                        .map(|pi| self.lower_pattern_item_with(pi, env, pending))
                        .collect::<Result<Vec<_>, _>>()?
                } else {
                    Vec::new()
                };
                pending[idx].arg_pats = arg_pats;
                return Ok(Pat::Var(ev));
            }
            let arg_pats: Vec<Pat> = if let Some(ap) = sp.child_rule("ArgumentPatterns")
                && let Some(ps) = ap.child_rule("Patterns")
            {
                ps.child_rules("PatternItem")
                    .into_iter()
                    .map(|pi| self.lower_pattern_item_with(pi, env, pending))
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                Vec::new()
            };
            if has_args
                && matches!(
                    parts
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .as_slice(),
                    ["List"] | ["scala", "List"] | ["scala", "collection", "immutable", "List"]
                )
            {
                let mut cur = Pat::Con {
                    ctor: "Nil".to_owned(),
                    tag: TAG_NIL,
                    args: Vec::new(),
                };
                for item in arg_pats.into_iter().rev() {
                    cur = Pat::Con {
                        ctor: "_Cons".to_owned(),
                        tag: TAG_CONS,
                        args: vec![item, cur],
                    };
                }
                return Ok(cur);
            }
            // ADR 0052: a constructor pattern names a constructor in scope.
            if let Some((cname, tag, arity)) = self.resolve_ctor(&parts, sp1)? {
                if arg_pats.len() != arity {
                    // `case P` without arguments compares with the object `P`.
                    return self.reject_pattern(sp);
                }
                let mut args = arg_pats;
                if let Some(layout) = self.cell_layout(&cname) {
                    args.resize(layout.fields.len(), Pat::Wild); // default: the fields of the body
                    for (arg, (_, cell)) in args.iter_mut().zip(&layout.fields) {
                        if *cell {
                            let value = std::mem::replace(arg, Pat::Wild); // default: replaced at once
                            *arg = Pat::Ref(Box::new(value));
                        }
                    }
                }
                return Ok(Pat::Con {
                    ctor: cname,
                    tag,
                    args,
                });
            }
            if parts.len() == 1 && parts[0] == "Some" && arg_pats.len() == 1 {
                return Ok(Pat::Con {
                    ctor: "Some".to_owned(),
                    tag: TAG_SOME,
                    args: arg_pats,
                });
            }
            if !has_args && let Some(m) = self.resolve_module_ref(&parts) {
                let sym = qualified_symbol(&m, "");
                let sym = sym.strip_suffix("__").unwrap_or(&sym).to_owned();
                if self
                    .class_metas
                    .get(&obj_meta_key(&sym))
                    .is_some_and(|cm| cm.kind == ClassKind::Object && !cm.parent_refs.is_empty())
                {
                    return Ok(Pat::Con {
                        ctor: "_Inst".to_owned(),
                        tag: TAG_INST,
                        // default: singleton object identity is checked by its `_Inst` tag hash
                        args: vec![Pat::Wild, Pat::Int(ctor_hash(&sym) as i64)],
                    });
                }
            }
            return Err(unresolved_at(sp1, &parts.join(".")));
        }
        self.reject_pattern(sp)
    }

    fn lower_pattern_item(&mut self, item: &CstNode) -> Result<Pat, String> {
        let empty = BTreeMap::new();
        let mut pending = Vec::new();
        self.lower_pattern_item_with(item, &empty, &mut pending)
    }

    /// A pattern in a list. A named one (`a = p`) and the rest of the list (`xs*`) are not
    /// lowered.
    fn lower_pattern_item_with(
        &mut self,
        item: &CstNode,
        env: &BTreeMap<String, Binding>,
        pending: &mut Vec<PendingExtractor>,
    ) -> Result<Pat, String> {
        match item.child_rule("Pattern") {
            Some(p) if item.child_rule("Id").is_none() => self.lower_pattern_with(p, env, pending),
            _ => self.reject_pattern(item),
        }
    }

    fn lift_closure(
        &mut self,
        mut params: Vec<String>,
        body: FrontendExpr,
        outer_scope: &BTreeSet<String>,
    ) -> FrontendExpr {
        if params.is_empty() {
            // `() => e` takes the argument that `call_function` gives (ADR 0316).
            params.push(self.fresh.fresh("_unit"));
        }
        let mut bound: BTreeSet<String> = params.iter().cloned().collect();
        let _ = &mut bound;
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

pub(crate) fn scala_op_spec(op: &str) -> (u8, bool) {
    let right = op.ends_with(':');
    let prec = if op == "||" {
        2
    } else if op == "&&" {
        3
    } else if op == "|" {
        4
    } else if op == "^" {
        5
    } else if op == "&" {
        6
    } else if op == "==" || op == "!=" {
        7
    } else if op.starts_with('<') || op.starts_with('>') {
        8
    } else if op == "::" || op.starts_with(':') {
        9
    } else if op.starts_with('+') || op.starts_with('-') {
        10
    } else if op.starts_with('*') || op.starts_with('/') || op.starts_with('%') {
        11
    } else {
        1
    };
    (prec, right)
}

fn negate(e: FrontendExpr) -> FrontendExpr {
    if_else(e, bool_lit(false), bool_lit(true)) // default: `!`
}

fn list_of(items: Vec<FrontendExpr>) -> FrontendExpr {
    let nil = make_con(TAG_NIL, "Nil", Vec::new());
    (items.into_iter().rev()).fold(nil, |t, h| make_con(TAG_CONS, "_Cons", vec![h, t]))
}

/// The `Vector` with the elements of a list.
fn vector(list: FrontendExpr) -> FrontendExpr {
    app(format!("{VECTOR}__new"), vec![list])
}

/// Add `text` to the end of the pieces of an interpolated string.
fn add_text<'a>(pieces: &mut Vec<Piece<'a>>, text: &str, node: &'a CstNode) {
    match pieces.last_mut() {
        Some(Piece::Text(last, _)) => last.push_str(text),
        _ => pieces.push(Piece::Text(text.to_owned(), node)),
    }
}

/// The call of a function value. One without parameters gets `()` (ADR 0316).
fn call_function(f: FrontendExpr, mut args: Vec<FrontendExpr>) -> FrontendExpr {
    if args.is_empty() {
        args.push(unit()); // default: an unused argument
    }
    call_closure(f, args)
}

fn promote_if_needed(e: FrontendExpr, is_flt: bool, want_flt: bool) -> FrontendExpr {
    if want_flt && !is_flt {
        prim(PrimOp::IntToFloat, vec![e])
    } else {
        e
    }
}

/// The string that `toString` gives for a value. A value of an unknown type is still written as
/// an integer.
fn to_text(te: TypedExpr) -> FrontendExpr {
    if te.is_text() {
        return string_text(te.expr);
    }
    if te.is_single() {
        return float_text(te.expr);
    }
    if te.is_float || te.ty == Ty::Con("Double".to_owned()) {
        return double_text(te.expr);
    }
    match te.ty.head_con() {
        Some("Boolean") => if_else(te.expr, str_lit("true"), str_lit("false")),
        Some("Char") => prim(PrimOp::CharToStr, vec![te.expr]),
        Some("Null") => str_lit("null"),
        _ => prim(PrimOp::IntToStr, vec![te.expr]),
    }
}

/// The comparison of integers with the name `op`, unless it is `==` or `!=`.
fn order_op(op: &str) -> Option<PrimOp> {
    Some(match op {
        "<" => PrimOp::Lt,
        "<=" => PrimOp::Le,
        ">" => PrimOp::Gt,
        ">=" => PrimOp::Ge,
        _ => return None,
    })
}

/// `l op r`, or `None` if no operator of the lowering does that to values of these types.
fn combine_infix(l: TypedExpr, op: &str, r: TypedExpr) -> Option<TypedExpr> {
    if l.is_text()
        && r.is_text()
        && let Some(prim_op) = order_op(op)
    {
        // default: `compare` gives 0 for equal strings
        let zero = int(0);
        let module = ModulePath::from_dotted("scala.runtime.StringOrder");
        let order = app(qualified_symbol(&module, "compare"), vec![l.expr, r.expr]);
        return Some(TypedExpr::boolean(prim(prim_op, vec![order, zero])));
    }
    let numeric = match op {
        "+" => !l.is_text() && !r.is_text(),
        "&&" | "||" | "::" | "->" | "==" | "!=" => false,
        _ => true,
    };
    if numeric && (is_not_scalar(&l) || is_not_scalar(&r)) {
        return None;
    }
    // `%`, a shift or a bit operation of a `Double`.
    if matches!(op, "%" | "&" | "|" | "^" | "<<" | ">>" | ">>>") && (l.is_float || r.is_float) {
        return None;
    }
    let is_null = |x: &TypedExpr| x.ty == Ty::Con("Null".to_owned());
    if matches!(op, "==" | "!=") && (is_null(&l) || is_null(&r)) {
        let same = equals_null(if is_null(&l) { r.expr } else { l.expr });
        return Some(TypedExpr::boolean(match op {
            "==" => same,
            _ => if_else(same, bool_lit(false), bool_lit(true)), // default: `!=`
        }));
    }
    Some(match op {
        "&&" => TypedExpr::boolean(if_else(l.expr, r.expr, bool_lit(false))), // default: `&&`
        "||" => TypedExpr::boolean(if_else(l.expr, bool_lit(true), r.expr)),
        "::" => TypedExpr::scalar(make_con(TAG_CONS, "_Cons", vec![l.expr, r.expr]))
            .with_ty(Ty::app(Ty::Con("List".to_owned()), l.ty)),
        "->" => TypedExpr::scalar(make_con(TAG_TUPLE2, "_Tuple2", vec![l.expr, r.expr]))
            .with_ty(Ty::apps(Ty::Con("_Tuple2".to_owned()), vec![l.ty, r.ty])),
        "+" if l.is_text() || r.is_text() => {
            TypedExpr::text(prim(PrimOp::Append, vec![to_text(l), to_text(r)]))
        }
        "+" | "-" | "*" | "/" => {
            let is_f = l.is_float || r.is_float;
            let le = promote_if_needed(l.expr, l.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let prim_op = match (op, is_f) {
                ("+", true) => PrimOp::FAdd,
                ("-", true) => PrimOp::FSub,
                ("*", true) => PrimOp::FMul,
                ("/", true) => PrimOp::FDiv,
                ("+", false) => PrimOp::Add,
                ("-", false) => PrimOp::Sub,
                ("*", false) => PrimOp::Mul,
                ("/", false) => PrimOp::Div,
                _ => unreachable!(),
            };
            TypedExpr {
                expr: prim(prim_op, vec![le, re]),
                is_float: is_f,
                is_array: false,
                is_str: false,
                is_fn: false,
                class_sym: None,
                ty: Ty::Con(if is_f { "Double" } else { "Int" }.to_owned()),
                full: Ty::Undetermined,
            }
        }
        "%" => TypedExpr::scalar(prim(PrimOp::Mod, vec![l.expr, r.expr])),
        "==" if l.is_text() && r.is_text() => TypedExpr::boolean(string_equals(l.expr, r.expr)),
        "!=" if l.is_text() && r.is_text() => TypedExpr::boolean(if_else(
            string_equals(l.expr, r.expr),
            bool_lit(false), // default: `!=` of equal strings
            bool_lit(true),
        )),
        "==" | "!=" | "<" | "<=" | ">" | ">=" => {
            let is_f = l.is_float || r.is_float;
            let le = promote_if_needed(l.expr, l.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let prim_op = match (op, is_f) {
                ("==", true) => PrimOp::FEq,
                ("!=", true) => PrimOp::FNe,
                ("<", true) => PrimOp::FLt,
                ("<=", true) => PrimOp::FLe,
                (">", true) => PrimOp::FGt,
                (">=", true) => PrimOp::FGe,
                ("==", false) => PrimOp::Eq,
                ("!=", false) => PrimOp::Ne,
                ("<", false) => PrimOp::Lt,
                ("<=", false) => PrimOp::Le,
                (">", false) => PrimOp::Gt,
                (">=", false) => PrimOp::Ge,
                _ => unreachable!(),
            };
            TypedExpr::boolean(prim(prim_op, vec![le, re]))
        }
        "&" => TypedExpr::scalar(prim(PrimOp::BitAnd, vec![l.expr, r.expr])),
        "|" => TypedExpr::scalar(prim(PrimOp::BitOr, vec![l.expr, r.expr])),
        "^" => TypedExpr::scalar(prim(PrimOp::BitXor, vec![l.expr, r.expr])),
        "<<" => TypedExpr::scalar(prim(PrimOp::Shl, vec![l.expr, r.expr])),
        ">>" => TypedExpr::scalar(prim(PrimOp::AShr, vec![l.expr, r.expr])),
        ">>>" => TypedExpr::scalar(prim(PrimOp::LShr, vec![l.expr, r.expr])),
        _ => return None,
    })
}

/// The clauses of a `MatchClause` or of a `.match`.
pub(crate) fn match_cases(node: &CstNode) -> Option<&CstNode> {
    let cases = node.child_rule("MatchCases")?;
    cases.child_rule("CaseClauses").or_else(|| {
        cases
            .child_rule("IndentCases")
            .and_then(|i| i.child_rule("CaseClauses"))
    })
}

/// The message of an exception of the library that is made without arguments.
fn default_message(class: &str) -> TypedExpr {
    if class == "scala__NotImplementedError" {
        TypedExpr::text(str_lit("an implementation is missing"))
    } else {
        TypedExpr::scalar(int(0)).with_ty(Ty::Con("Null".to_owned())) // default: `null`
    }
}

/// `e: Throwable` or `_: Throwable` in a `catch`, which every exception matches.
fn all_exceptions_pattern(pn: &CstNode) -> Option<Pat> {
    let [p1] = pn.child_rules("Pattern1")[..] else {
        return None;
    };
    let ty = p1.child_rule("RefinedType")?.collect_text();
    if !matches!(
        ty.trim(),
        "Throwable" | "scala.Throwable" | "java.lang.Throwable"
    ) {
        return None;
    }
    let name = p1.child_rule("PatVar")?.collect_text();
    Some(match name.trim() {
        "_" => Pat::Wild, // default: `_`
        name => Pat::Var(name.to_owned()),
    })
}

fn lower_literal(lit: &CstNode) -> Result<TypedExpr, String> {
    let txt = lit.collect_text();
    let trimmed = txt.trim();
    if trimmed == "true" {
        return Ok(TypedExpr::scalar(bool_lit(true)).with_ty(Ty::Con("Boolean".to_owned())));
    }
    if trimmed == "false" {
        // default: `false`
        return Ok(TypedExpr::scalar(bool_lit(false)).with_ty(Ty::Con("Boolean".to_owned())));
    }
    if trimmed == "null" {
        let null = TypedExpr::scalar(int(0)); // default: `null`
        return Ok(null.with_ty(Ty::Con("Null".to_owned())));
    }
    if let Some(tok) = find_token_kind(lit, "FloatingPointLiteral") {
        let neg = trimmed.starts_with('-');
        let clean: String = tok
            .text
            .chars()
            .filter(|c| *c != '_' && !matches!(c, 'f' | 'F' | 'd' | 'D'))
            .collect();
        let v: f64 = clean
            .parse()
            .map_err(|e| format!("invalid float literal '{trimmed}': {e}"))?;
        if tok.text.ends_with(['f', 'F']) {
            let v: f32 = clean
                .parse()
                .map_err(|e| format!("invalid float literal '{trimmed}': {e}"))?;
            let v = f64::from(if neg { -v } else { v });
            return Ok(TypedExpr::single(float_lit(v)));
        }
        return Ok(TypedExpr::float(float_lit(if neg { -v } else { v })));
    }
    if let Some(tok) = find_token_kind(lit, "IntegerLiteral") {
        let neg = trimmed.starts_with('-');
        let is_long = tok.text.ends_with(['l', 'L']);
        let v = parse_int_text(&tok.text)?;
        let ty = if is_long { "Long" } else { "Int" };
        return Ok(TypedExpr::scalar(int(if neg { -v } else { v })).with_ty(Ty::Con(ty.to_owned())));
    }
    if let Some(tok) = find_token_kind(lit, "CharacterLiteral") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        let code = escape::scala(inner)
            .and_then(|codes| escape::single(&codes))
            .map_err(|e| escape::at(tok, &e))?;
        return Ok(TypedExpr::scalar(int(code)).with_ty(Ty::Con("Char".to_owned())));
    }
    if let Some(tok) = find_token_kind(lit, "StringLiteral") {
        let s = if let Some(inner) = tok
            .text
            .strip_prefix("\"\"\"")
            .and_then(|x| x.strip_suffix("\"\"\""))
        {
            inner.to_owned()
        } else if let Some(inner) = tok.text.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
            escape::scala(inner)
                .and_then(escape::text)
                .map_err(|e| escape::at(tok, &e))?
        } else {
            tok.text.clone()
        };
        return Ok(TypedExpr::text(str_lit(s)));
    }
    Err(unsupported_expression(lit))
}

pub(crate) fn find_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
    if n.is_token && n.kind == kind {
        return Some(n);
    }
    for c in &n.children {
        if let Some(hit) = find_token_kind(c, kind) {
            return Some(hit);
        }
    }
    None
}

fn parse_int_text(s: &str) -> Result<i64, String> {
    let is_long = s.ends_with(['l', 'L']);
    let clean: String = s
        .chars()
        .filter(|c| *c != '_' && !matches!(c, 'l' | 'L'))
        .collect();
    if let Some(hex) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        if is_long {
            u64::from_str_radix(hex, 16)
                .map(|v| v as i64)
                .map_err(|e| format!("bad hex '{s}': {e}"))
        } else {
            u32::from_str_radix(hex, 16)
                .map(|v| i64::from(v as i32))
                .map_err(|e| format!("bad hex '{s}': {e}"))
        }
    } else if let Some(bin) = clean
        .strip_prefix("0b")
        .or_else(|| clean.strip_prefix("0B"))
    {
        if is_long {
            u64::from_str_radix(bin, 2)
                .map(|v| v as i64)
                .map_err(|e| format!("bad bin '{s}': {e}"))
        } else {
            u32::from_str_radix(bin, 2)
                .map(|v| i64::from(v as i32))
                .map_err(|e| format!("bad bin '{s}': {e}"))
        }
    } else {
        clean
            .parse::<i64>()
            .map_err(|e| format!("bad int '{s}': {e}"))
    }
}

fn is_float_type_text(ty: &str) -> bool {
    let t = ty.trim();
    t == "Double" || t == "Float" || t == "scala.Double" || t == "scala.Float"
}

pub(crate) fn node_id_text(id: &CstNode) -> String {
    let t = id.collect_text();
    let trimmed = t.trim();
    trimmed
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .unwrap_or(trimmed)
        .to_owned()
}

pub(crate) fn stat_has_keyword(n: &CstNode, kw: &str) -> bool {
    if n.children.iter().any(|c| c.is_token && c.text == kw) || has_kw(n, kw) {
        return true;
    }
    n.child_rule("Modifiers").is_some_and(|m| {
        m.child_rules("Modifier")
            .into_iter()
            .any(|md| md.collect_text().trim() == kw || has_kw(md, kw))
    })
}

/// `env` with the variables a pattern binds.
fn with_pattern_vars(
    mut env: BTreeMap<String, Binding>,
    p_env: &BTreeMap<String, String>,
) -> BTreeMap<String, Binding> {
    for (k, v) in p_env {
        env.insert(
            k.clone(),
            Binding::Val {
                var: v.clone(),
                is_float: false,
                is_array: false,
            },
        );
    }
    env
}

/// Collect `Item` nodes from recursive PEG list rules like `TopStats <- TopStat TopMore*` / `Block <- BlockStat BlockMore*`.
/// The declaration node to report: the first rule child that is not an annotation or modifier.
pub(crate) fn has_kw(node: &CstNode, kw: &str) -> bool {
    node.children.iter().any(|c| {
        if c.is_token {
            let t = c.text.trim();
            let after_paren = t.trim_start_matches('(').trim();
            t == kw
                || after_paren == kw
                || (kw == "super" && (t == "super." || t.starts_with("super.")))
        } else {
            (c.kind == "K" || c.kind.starts_with("K<")) && c.collect_text().trim() == kw
        }
    })
}

fn decl_node(node: &CstNode) -> &CstNode {
    node.children
        .iter()
        .find(|ch| !ch.is_token && !matches!(ch.kind.as_str(), "Annotations" | "Modifiers"))
        .unwrap_or(node)
}

pub(crate) fn template_stats_from_body_container(node: &CstNode) -> Vec<&CstNode> {
    let mut tstats = Vec::new();
    if let Some(tb) = node.child_rule("TemplateBody")
        && let Some(ts) = tb.child_rule("TemplateStats")
    {
        collect_list_nodes(
            ts,
            "TemplateStat",
            "TemplateMore",
            "TemplateStats",
            &mut tstats,
        );
    }
    tstats
}

pub(crate) fn collect_list_nodes<'a>(
    node: &'a CstNode,
    item_kind: &str,
    more_kind: &str,
    self_kind: &str,
    out: &mut Vec<&'a CstNode>,
) {
    for ch in &node.children {
        if ch.kind == item_kind {
            out.push(ch);
        } else if ch.kind == more_kind {
            for mch in &ch.children {
                if mch.kind == item_kind {
                    out.push(mch);
                }
            }
        } else if ch.kind == self_kind {
            collect_list_nodes(ch, item_kind, more_kind, self_kind, out);
        }
    }
}

fn extract_cls_param_names(cc: &CstNode) -> Vec<String> {
    let mut names = Vec::new();
    for cp in cc.find_all("ClsParam") {
        if let Some(p) = cp.child_rule("Param")
            && let Some(id) = p.child_rule("Id")
        {
            names.push(node_id_text(id));
        }
    }
    names
}

/// The number of parameters of a `def`, and the size of each of its parameter lists when
/// they are known (ADR 0063).
type CalleeShape = (usize, Option<Vec<usize>>);

/// The sizes of the parameter lists that a call with `given` arguments leaves (ADR 0063):
/// the lists after those the arguments fill. `None` when the lists are not known, or the
/// arguments end inside a list.
fn remaining_lists(lists: Option<&[usize]>, given: usize, arity: usize) -> Option<Vec<usize>> {
    let mut filled = 0;
    let rest: Vec<usize> = lists?
        .iter()
        .copied()
        .filter(|&n| {
            filled += n;
            filled > given
        })
        .collect();
    (rest.iter().sum::<usize>() + given == arity).then_some(rest)
}

/// The `Param`s of the lists that a call gives.
fn explicit_params(dpc: &CstNode) -> Vec<&CstNode> {
    dpc.child_rules("DefTermClause")
        .into_iter()
        .filter(|clause| !is_implicit_term_clause(clause))
        .flat_map(|clause| clause.find_all("DefTermParam"))
        .filter_map(|dp| dp.child_rule("Param"))
        .filter(|p| p.child_rule("Id").is_some())
        .collect()
}

fn extract_def_params(dpc: &CstNode) -> Vec<(String, bool, bool)> {
    explicit_params(dpc)
        .into_iter()
        .filter_map(|p| {
            let name = node_id_text(p.child_rule("Id")?);
            let ty_txt = p
                .child_rule("ParamType")
                .map(param_type_text)
                .unwrap_or_default();
            Some((name, is_float_type_text(&ty_txt), ty_txt.contains("Array[")))
        })
        .collect()
}

/// The names of the parameters of a function literal, with the types they are given.
pub(crate) fn fun_params(fp: &CstNode) -> Vec<(String, Option<&CstNode>)> {
    if let Some(bs) = fp.child_rule("Bindings") {
        return bs
            .find_all("Binding")
            .into_iter()
            .filter_map(|b| {
                let name = match b.child_rule("Id") {
                    Some(id) => node_id_text(id),
                    None if has_symbol(b, "_") => "_".to_owned(),
                    None => return None,
                };
                Some((name, b.child_rule("Type")))
            })
            .collect();
    }
    if let Some(id) = fp.child_rule("Id") {
        return vec![(node_id_text(id), None)];
    }
    if fp.has_token("_") {
        return vec![("_".to_owned(), None)];
    }
    Vec::new()
}

/// The end of the first `count` names of a path that starts at `node`. `ends` has the ends of the
/// names, and is empty for a name alone.
fn name_end(node: &CstNode, ends: &[usize], count: usize) -> usize {
    let end = count.checked_sub(1).and_then(|i| ends.get(i)).copied();
    end.unwrap_or(node.span.end.offset)
}

/// The names of the type parameters of a `def`.
fn type_params_of(dd: &CstNode) -> Vec<String> {
    dd.child_rule("DefParamClauses")
        .and_then(|p| p.child_rule("DefTypeParamClause"))
        .map_or_else(Vec::new, |c| extract_type_params_and_bounds(c).0)
}
