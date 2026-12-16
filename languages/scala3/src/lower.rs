//! CST -> `FrontendCoreModule` lowering for Scala 3 via `libpeghs` (`Scala3.hpeg`).

use crate::classes::{
    ClassFieldMeta, ClassKind, ClassMethodMeta, OBJ_INST_SUFFIX, ScalaClassMeta, ScalaValKind,
    TAG_INST, VAL_GET_OP_SUFFIX, VAL_INIT_SUFFIX, VAL_META_PREFIX, VAL_SET_OP_SUFFIX,
    collect_pattern_vars, env_class_metas, env_val_metas, field_cell_name, linearized_ancestors,
    parent_constr_apps, resolve_parent_symbol, vt_call, vt_key_field_get, vt_key_field_set,
    vt_key_method, vt_key_setter, vt_key_super,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms, fold_infix};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, call_closure, case_expr, clean_sym, ctor_hash, float_lit,
    if_else, int, let_in, make_con, make_mimoid_entry, make_module, perform, prim, rt_println,
    simple_fn, str_lit, throw_expr, try_catch, unescape_string, unit, var, while_loop,
};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind, generated_symbol,
    qualified_symbol,
};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar, unknown_module, unsupported_declaration};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

const SCALA3_GRAMMAR: &str = include_str!("../grammar/Scala3.hpeg");
const SCALA3_TRIVIA: &[&str] = &["Ws", "Comment", "Newline"];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE3: u32 = 105;
const TAG_TUPLE4: u32 = 106;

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
};

pub fn parse(source: &str) -> Result<CstNode, String> {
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
    _path: &Path,
    cst: &CstNode,
    input_index: usize,
    is_entry: bool,
    env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    let mut ctx = LowerCtx::new(input_index, Rc::new(env.clone()));
    ctx.lower_compilation_unit(cst, is_entry)?;
    ctx.drain_arms()?;
    Ok(make_module("scala3", ctx.ctors, ctx.funcs))
}

/// The `TopStat` nodes of a compilation unit.
fn top_stats(root: &CstNode) -> Vec<&CstNode> {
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
fn package_path(stats: &[&CstNode]) -> ModulePath {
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
fn template_stats(node: &CstNode) -> Vec<&CstNode> {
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

type InterfaceModules = Vec<(ModulePath, Vec<ExportedName>)>;

fn interface_modules(cst: &CstNode) -> InterfaceModules {
    let stats = top_stats(cst);
    let package = package_path(&stats);
    // The enclosing packages, so that `import a.*` of a package with only subpackages resolves.
    let mut out: InterfaceModules = (0..package.0.len())
        .map(|k| (ModulePath(package.0[..k].to_vec()), Vec::new()))
        .collect();
    collect_stats(&package, &stats, &mut out);
    out
}

/// The names of the top statements `stats` of the package `module`, and of the modules
/// nested in them (ADR 0056): `object`s and `package a { ... }` blocks.
fn collect_stats(module: &ModulePath, stats: &[&CstNode], out: &mut InterfaceModules) {
    let mut names = Vec::new();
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
        let Some(def) = stat.child_rule("Def") else {
            continue;
        };
        let public = !is_private(stat);
        if let Some(dd) = def.child_rule("DefDef") {
            names.extend(def_export(module, dd, public).into_iter().flatten());
        } else if let Some(pd) = def.child_rule("PatDef") {
            names.extend(patdef_exports(module, stat, def, pd, public));
        } else if let Some(tmpl) = def.child_rule("TmplDef") {
            collect_tmpl(module, tmpl, public, &mut names, out);
        }
    }
    out.push((module.clone(), names));
}

/// The full path and the top statements of a `package a.b { ... }` block inside `module`
/// (ADR 0056): `module` plus `a.b`, plus the `package` clauses without a body at the top of
/// the block. `None` for a `package` clause without a body.
fn packaging_block<'a>(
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

fn collect_tmpl(
    module: &ModulePath,
    tmpl: &CstNode,
    public: bool,
    names: &mut Vec<ExportedName>,
    out: &mut InterfaceModules,
) {
    if let Some(obj) = tmpl.child_rule("ObjectDef") {
        collect_object(module, obj, public, names, out);
    } else if let Some(cd) = tmpl.child_rule("ClassDef") {
        if let Some((symbol, name, fields)) = class_ctor(module, cd) {
            let kind = if has_kw(tmpl, "trait") {
                ClassKind::Trait
            } else if has_kw(tmpl, "case") {
                ClassKind::CaseClass
            } else {
                ClassKind::Class
            };
            let meta = build_class_meta(module, &symbol, kind, cd);
            if matches!(kind, ClassKind::CaseClass)
                || (!meta.has_body_defs && meta.parent_refs.is_empty())
            {
                names.push(ctor_export(name, symbol, fields.len(), public));
            } else {
                names.push(ExportedName {
                    name,
                    symbol: format!("{symbol}__new"),
                    kind: NameKind::Function {
                        arity: meta.ctor_params.len(),
                    },
                    public,
                });
            }
            names.push(meta.to_exported());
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
                enum_exports.extend(def_export(&path, dd, pub_m).into_iter().flatten());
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
    let obj_meta = build_class_meta(module, &obj_sym, ClassKind::Object, obj);
    if !obj_meta.parent_refs.is_empty() {
        parent.push(obj_meta.to_exported());
    }
    let mut names = Vec::new();
    for ts in template_stats(obj) {
        let Some(def) = ts.child_rule("Def") else {
            continue;
        };
        let public = !is_private(ts);
        if let Some(dd) = def.child_rule("DefDef") {
            names.extend(def_export(&path, dd, public).into_iter().flatten());
        } else if let Some(pd) = def.child_rule("PatDef") {
            names.extend(patdef_exports(&path, ts, def, pd, public));
        } else if let Some(tmpl) = def.child_rule("TmplDef") {
            collect_tmpl(&path, tmpl, public, &mut names, out);
        }
    }
    out.push((path, names));
}

/// The name of a `def`, and for a `def` with parameters a hidden name that carries the
/// sizes of its parameter lists to the other files (ADR 0063).
fn def_export(module: &ModulePath, dd: &CstNode, public: bool) -> Option<Vec<ExportedName>> {
    let name = dd.child_rule("Id").map(node_id_text)?;
    let symbol = qualified_symbol(module, &name);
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
    let kind = match params {
        Some(p) => NameKind::Function {
            arity: extract_def_params(p).len(),
        },
        None => NameKind::Value,
    };
    Some(
        std::iter::once(ExportedName {
            symbol,
            name,
            kind,
            public,
        })
        .chain(lists)
        .collect(),
    )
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

/// The number of parameters in each parameter list of `DefParamClauses`.
fn clause_sizes(p: &CstNode) -> Vec<usize> {
    p.child_rules("DefTermClause")
        .into_iter()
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
fn unsupported_expression(node: &CstNode) -> String {
    format!(
        "{}:{}: unsupported expression `{}`",
        node.span.start.line, node.span.start.column, node.kind
    )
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

fn patdef_bound_names(pd: &CstNode) -> Vec<String> {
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
    let ty_txt = pd
        .child_rule("Type")
        .map(|t| t.collect_text())
        .unwrap_or_default();
    let is_float = is_float_type_text(&ty_txt);
    let is_arr = ty_txt.contains("Array[");
    let is_str = ty_txt.trim() == "String";
    let mut out = Vec::new();
    for name in patdef_bound_names(pd) {
        let sym = qualified_symbol(module, &name);
        out.push(ExportedName {
            name,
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
            let ty_txt = p
                .child_rule("ParamType")
                .map(|pt| pt.collect_text())
                .unwrap_or_default();
            let is_var = has_kw(cp, "var");
            out.push(ClassFieldMeta {
                name: node_id_text(id),
                is_var,
                is_lazy: false,
                is_float: is_float_type_text(&ty_txt),
                is_array: ty_txt.contains("Array["),
                is_str: ty_txt.trim() == "String",
                has_init: true,
            });
        }
    }
    out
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
                });
            }
        }
    }
    (body_fields, methods, has_body_defs)
}

fn build_class_meta(
    module: &ModulePath,
    symbol: &str,
    kind: ClassKind,
    node: &CstNode,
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
    let (body_fields, methods, has_body_defs) = collect_template_members(&tstats);
    ScalaClassMeta {
        symbol: symbol.to_owned(),
        module_path: module.clone(),
        kind,
        parent_refs,
        ctor_params,
        body_fields,
        methods,
        enum_cases: Vec::new(),
        has_body_defs,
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
        body_fields,
        methods,
        enum_cases,
        has_body_defs,
    }
}

fn template_self_alias(node: &CstNode) -> Option<String> {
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
fn class_ctor(module: &ModulePath, cd: &CstNode) -> Option<(String, String, Vec<String>)> {
    let name = cd.child_rule("Id").map(node_id_text)?;
    let fields = cd
        .child_rule("ClassConstr")
        .map(extract_cls_param_names)
        .unwrap_or_default();
    Some((qualified_symbol(module, &name), name, fields))
}

/// The module path of an `enum` and its cases: `(symbol, name, field names)`.
type EnumCases = (ModulePath, Vec<(String, String, Vec<String>)>);

fn enum_cases(module: &ModulePath, ed: &CstNode) -> Option<EnumCases> {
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
enum ImportItem {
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

fn any_kind(_: &NameKind) -> bool {
    true
}

fn is_ctor_kind(k: &NameKind) -> bool {
    matches!(k, NameKind::Constructor { .. })
}

fn is_value_kind(k: &NameKind) -> bool {
    matches!(k, NameKind::Function { .. } | NameKind::Value)
}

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
    },
    InstanceMethod {
        name: String,
        ret_float: bool,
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
    class_sym: Option<String>,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: false,
            class_sym: None,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_array: false,
            is_str: false,
            class_sym: None,
        }
    }

    fn array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
            is_str: false,
            class_sym: None,
        }
    }

    fn text(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: true,
            class_sym: None,
        }
    }

    fn inst(expr: FrontendExpr, sym: impl Into<String>) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: false,
            class_sym: Some(sym.into()),
        }
    }
}

type EnumMethodEntry = Vec<(String, String, u32, usize)>;
type ValMetaEntry = (ScalaValKind, bool, bool, bool);

/// A lexically enclosing module: a package (or `package a { ... }` block) or an `object`.
#[derive(Debug, Clone)]
struct Scope {
    path: ModulePath,
    package: bool,
}

struct LowerCtx {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    /// `case class` field metadata: field_name -> list of `(ctor_symbol, tag, arity, index)`.
    field_accessors: BTreeMap<String, Vec<(String, u32, usize, usize)>>,
    /// Function return types (`sym -> is_float`) known in this file.
    fn_ret_float: BTreeMap<String, bool>,
    entry_target: Option<String>,
    /// The names of all inputs (ADR 0052).
    env: Rc<NameEnv>,
    input_index: usize,
    /// The module being lowered: the package, or the package plus an `object` name.
    module_path: ModulePath,
    /// The enclosing packages and objects, outermost first (ADR 0056).
    scopes: Vec<Scope>,
    /// The names this file defines in each of its modules (ADR 0052: the names of a package
    /// that this file defines come before imports; those of other files come after).
    file_names: BTreeMap<ModulePath, BTreeSet<String>>,
    /// The imports in scope, in source order.
    imports: Vec<ImportItem>,
    /// The name generators of the modules lowered so far, by module path.
    fresh_by_module: BTreeMap<ModulePath, Fresh>,
    arm: Rc<ArmState>,
    /// The number of parameters in each parameter list of the `def`s of this file, by
    /// symbol (ADR 0063).
    param_lists: Rc<BTreeMap<String, Vec<usize>>>,
    /// The parameter lists of the local `def`s, by lifted symbol (ADR 0063).
    local_param_lists: BTreeMap<String, Vec<usize>>,
    /// Class/trait/object/enum metadata collected across all inputs (ADR 0070).
    class_metas: Rc<BTreeMap<String, ScalaClassMeta>>,
    /// Top-level & object `val`/`var`/`lazy val` metadata across all inputs (ADR 0070).
    val_metas: Rc<BTreeMap<String, ValMetaEntry>>,
    /// Static class symbol for local IR variables (`_x -> "C"`) when known.
    var_classes: BTreeMap<String, String>,
    /// Static return class symbol for functions/methods.
    fn_ret_class: BTreeMap<String, String>,
    /// Currently lowered class/trait/anonymous class symbol and its `this` IR var.
    current_class: Option<String>,
    current_this: Option<String>,
    /// All method/field names defined on any class/trait in `NameEnv`.
    all_class_members: Rc<BTreeSet<String>>,
    /// Enum methods indexed by method name -> `(enum_sym, case_ctor_sym, tag, arity)`.
    enum_by_method: Rc<BTreeMap<String, EnumMethodEntry>>,
}

impl LowerCtx {
    fn new(input_index: usize, env: Rc<NameEnv>) -> Self {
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
        }
        for m in class_metas.values() {
            if m.kind == ClassKind::Enum {
                for (csym, tag, arity) in &m.enum_cases {
                    ctors.register_fixed(csym, *tag, *arity);
                }
            }
        }

        Self {
            ctors,
            funcs: Vec::new(),
            fresh: Fresh::with_prefix(generated_symbol(&ModulePath::default(), input_index, "")),
            field_accessors: BTreeMap::new(),
            fn_ret_float: BTreeMap::new(),
            entry_target: None,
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
            fn_ret_class: BTreeMap::new(),
            current_class: None,
            current_this: None,
            all_class_members: Rc::new(all_class_members),
            enum_by_method: Rc::new(enum_by_method),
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
            entry_target: None,
            env: self.env.clone(),
            input_index: self.input_index,
            module_path: self.module_path.clone(),
            scopes: self.scopes.clone(),
            file_names: self.file_names.clone(),
            imports: self.imports.clone(),
            fresh_by_module: BTreeMap::new(),
            arm: self.arm.clone(),
            param_lists: self.param_lists.clone(),
            local_param_lists: self.local_param_lists.clone(),
            class_metas: self.class_metas.clone(),
            val_metas: self.val_metas.clone(),
            var_classes: self.var_classes.clone(),
            fn_ret_class: self.fn_ret_class.clone(),
            current_class: self.current_class.clone(),
            current_this: self.current_this.clone(),
            all_class_members: self.all_class_members.clone(),
            enum_by_method: self.enum_by_method.clone(),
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
    fn enter_module(&mut self, path: ModulePath, package: bool) -> (ModulePath, Fresh) {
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
        (prev_module, prev_fresh)
    }

    fn leave_module(&mut self, (prev_module, prev_fresh): (ModulePath, Fresh)) {
        self.scopes.pop();
        let fresh = std::mem::replace(&mut self.fresh, prev_fresh);
        let path = std::mem::replace(&mut self.module_path, prev_module);
        self.fresh_by_module.insert(path, fresh);
    }

    fn lower_compilation_unit(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        let stats = top_stats(root);
        let package = package_path(&stats);
        let mut lists = env_param_lists(&self.env);
        collect_param_lists(&package, &stats, &mut lists);
        self.param_lists = Rc::new(lists);
        for (path, names) in interface_modules(root) {
            self.file_names
                .entry(path)
                .or_default()
                .extend(names.into_iter().map(|n| n.name));
        }
        let outer = self.enter_module(package, true);
        self.lower_top_stats(&stats, is_entry)?;
        self.leave_module(outer);
        if is_entry
            && let Some(ref target) = self.entry_target
            && !self.funcs.iter().any(|f| f.name == "mimoid_entry")
        {
            self.funcs.push(make_mimoid_entry(target));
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
        let Some(def) = stat.child_rule("Def") else {
            return Err(unsupported_declaration(decl_node(stat)));
        };
        if let Some(dd) = def.child_rule("DefDef") {
            let f = self.lower_top_def(dd, &BTreeMap::new(), &BTreeSet::new())?;
            self.funcs.push(f);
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
        let arity = fields.len();
        let tag = self.ctors.get_or_register(&symbol, arity);
        for (idx, fname) in fields.into_iter().enumerate() {
            self.field_accessors
                .entry(fname)
                .or_default()
                .push((symbol.clone(), tag, arity, idx));
        }
    }

    /// Bring the names of an `import` into scope (ADR 0052). An `import` of a module that is
    /// neither among the inputs nor in the standard library is an error; `export` is not
    /// handled.
    fn push_import(&mut self, imp: &CstNode) -> Result<(), String> {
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
            None if is_stdlib_path(path) => Ok(()),
            None => Err(unknown_module(imp, &path.join("."))),
        }
    }

    /// A name of `path` whose kind satisfies `want`; with `public_only`, only a public one.
    fn find_in(
        &self,
        path: &ModulePath,
        name: &str,
        public_only: bool,
        want: fn(&NameKind) -> bool,
    ) -> Option<ExportedName> {
        self.env
            .modules
            .get(path)?
            .names
            .iter()
            .find(|n| {
                n.name == name
                    && (n.public || !public_only)
                    && !matches!(n.kind, NameKind::Module)
                    && want(&n.kind)
            })
            .cloned()
    }

    /// Resolve an unqualified name that is not a local (ADR 0052, ADR 0056 `I2`): the
    /// enclosing scopes from the innermost outward (an `object` with its private names, a
    /// package with the definitions this file gives it), then the imports (a named import
    /// beats a wildcard one; two of the same strength that give different definitions are an
    /// error), then the other files of the enclosing packages, innermost first. Builtins are
    /// the caller's.
    fn resolve_name(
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
        Ok(self
            .scopes
            .iter()
            .rev()
            .filter(|s| s.package)
            .find_map(|s| self.find_in(&s.path, name, false, want)))
    }

    /// Resolve the module that `parts` names: a module nested in the enclosing scopes, from
    /// the innermost outward (ADR 0056 `I3`), then (ADR 0052) a full module path, an imported
    /// module or its alias, and a module relative to a wildcard import. A module inside a
    /// `private` or `protected` object is found only from inside that object's parent.
    fn resolve_module_ref(&self, parts: &[String]) -> Option<ModulePath> {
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

    /// Resolve a qualified name `M.f` (or `M.f.g...`, where the parts after `f` are member
    /// accesses on its value): the longest prefix that names a module, then the member in
    /// it. Private members are found only from the module itself and the modules inside
    /// it. Returns the definition and the number of parts it covers.
    fn resolve_qualified(
        &self,
        parts: &[String],
        want: fn(&NameKind) -> bool,
    ) -> Option<(ExportedName, usize)> {
        (1..parts.len()).rev().find_map(|k| {
            let m = self.resolve_module_ref(&parts[..k])?;
            let private_ok = self.module_path.0.starts_with(&m.0);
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
                self.ctors.get_or_register(&n.symbol, arity);
                Some((n.symbol, tag, arity))
            }
            _ => None,
        }))
    }

    /// A call of a resolved definition.
    fn apply_resolved(&mut self, n: &ExportedName, args: Vec<TypedExpr>) -> TypedExpr {
        let args: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
        match n.kind {
            NameKind::Constructor { tag, arity } => {
                self.ctors.get_or_register(&n.symbol, args.len().max(arity));
                let class_sym = self
                    .class_metas
                    .values()
                    .find(|m| {
                        m.symbol == n.symbol
                            || m.enum_cases.iter().any(|(cs, _, _)| cs == &n.symbol)
                    })
                    .map(|m| m.symbol.clone());
                TypedExpr {
                    expr: make_con(tag, n.symbol.clone(), args),
                    is_float: false,
                    is_array: false,
                    is_str: false,
                    class_sym,
                }
            }
            _ => TypedExpr {
                expr: app(n.symbol.clone(), args),
                is_float: self.fn_ret_float.get(&n.symbol).copied().unwrap_or(false)
                    || self.val_metas.get(&n.symbol).is_some_and(|v| v.1),
                is_array: self.val_metas.get(&n.symbol).is_some_and(|v| v.2),
                is_str: self.val_metas.get(&n.symbol).is_some_and(|v| v.3),
                class_sym: self.fn_ret_class.get(&n.symbol).cloned(),
            },
        }
    }

    /// The value of a resolved definition referenced without arguments: a nullary
    /// constructor, or a call of a definition without parameters.
    fn value_of_resolved(&mut self, n: &ExportedName) -> TypedExpr {
        match n.kind {
            NameKind::Constructor { arity: 0, .. }
            | NameKind::Function { arity: 0 }
            | NameKind::Value => self.apply_resolved(n, Vec::new()),
            _ => TypedExpr::scalar(var(n.symbol.clone())),
        }
    }

    /// The value of a (possibly qualified) name referenced without arguments (ADR 0052).
    fn lower_name_value(
        &mut self,
        parts: &[String],
        env: &BTreeMap<String, Binding>,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        if let [raw] = parts {
            if let Some(b) = env.get(raw) {
                return Ok(self.eval_binding(b));
            }
            if let Some(n) = self.resolve_name(raw, any_kind, node)? {
                return Ok(self.value_of_resolved(&n));
            }
            if let Some(m) = self.resolve_module_ref(parts) {
                let sym = qualified_symbol(&m, "");
                let sym = sym.strip_suffix("__").unwrap_or(&sym).to_owned();
                if self
                    .class_metas
                    .get(&sym)
                    .is_some_and(|cm| cm.kind == ClassKind::Object && !cm.parent_refs.is_empty())
                {
                    return Ok(TypedExpr::inst(
                        app(format!("{sym}{OBJ_INST_SUFFIX}"), Vec::new()),
                        sym,
                    ));
                }
            }
            return Err(unresolved_at(node, raw));
        }
        if let Some((n, used)) = self.resolve_qualified(parts, any_kind) {
            let mut cur = self.value_of_resolved(&n);
            for p in &parts[used..] {
                cur = self.lower_property(cur, p);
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
                    .get(&obj_sym)
                    .is_some_and(|cm| cm.kind == ClassKind::Object && !cm.parent_refs.is_empty())
                {
                    let mut cur = TypedExpr::inst(
                        app(format!("{obj_sym}{OBJ_INST_SUFFIX}"), Vec::new()),
                        obj_sym,
                    );
                    for p in &parts[k..] {
                        cur = self.lower_property(cur, p);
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
                .get(&sym)
                .is_some_and(|cm| cm.kind == ClassKind::Object && !cm.parent_refs.is_empty())
            {
                return Ok(TypedExpr::inst(
                    app(format!("{sym}{OBJ_INST_SUFFIX}"), Vec::new()),
                    sym,
                ));
            }
        }
        Err(unresolved_at(node, &parts.join(".")))
    }

    fn lower_object(&mut self, obj: &CstNode, is_entry: bool) -> Result<(), String> {
        let obj_name = obj
            .child_rule("Id")
            .map(node_id_text)
            .ok_or("object missing Id")?;
        let tstats = template_stats(obj);
        let obj_sym = qualified_symbol(&self.module_path, &obj_name);
        let obj_meta = self.class_metas.get(&obj_sym).cloned();
        let has_parents = obj_meta.as_ref().is_some_and(|m| !m.parent_refs.is_empty());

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
                    let full_sym = qualified_symbol(&self.module_path, &node_id_text(id_n));
                    let ret_f = dd
                        .child_rule("Type")
                        .is_some_and(|t| is_float_type_text(&t.collect_text()));
                    self.fn_ret_float.insert(full_sym, ret_f);
                }
            }
        }

        // ADR 0051 & ADR 0070: lowered `def`, `val`/`var`, `class`/`trait`/`enum`, `object`.
        for ts in &tstats {
            if let Some(imp) = ts.child_rule("Import") {
                self.push_import(imp)?;
                continue;
            }
            if ts.child_rule("EndMarker").is_some() {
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
                let f_impl = self.lower_object_method_impl(&obj_sym, dd)?;
                let mname = dd.child_rule("Id").map(node_id_text).unwrap_or_default();
                let static_sym = qualified_symbol(&self.module_path, &mname);
                let impl_sym = f_impl.name.clone();
                let pnames: Vec<String> = (1..f_impl.params.len())
                    .map(|k| self.fresh.fresh(&format!("_oa{k}")))
                    .collect();
                let mut call_args = vec![app(format!("{obj_sym}{OBJ_INST_SUFFIX}"), Vec::new())];
                call_args.extend(pnames.iter().map(var));
                self.funcs.push(f_impl);
                self.funcs.push(simple_fn(
                    static_sym,
                    true,
                    pnames,
                    app(impl_sym, call_args),
                ));
                continue;
            }
            let f = self.lower_top_def(dd, &BTreeMap::new(), &BTreeSet::new())?;
            if is_main && is_entry {
                if f.params.is_empty() {
                    self.entry_target = Some(f.name.clone());
                } else {
                    // main(args: Array[String]): generate 0-arg wrapper for mimoid_entry.
                    let wrap = generated_symbol(&self.module_path, self.input_index, "main_entry0");
                    let target_call = f.name.clone();
                    self.entry_target = Some(wrap.clone());
                    self.funcs.push(f);
                    self.funcs.push(simple_fn(
                        wrap,
                        true,
                        Vec::new(),
                        app(target_call, vec![int(0)]),
                    ));
                    continue;
                }
            }
            self.funcs.push(f);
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

    fn combine_compound_op(
        op: &str,
        cur: FrontendExpr,
        cur_flt: bool,
        rhs: TypedExpr,
    ) -> FrontendExpr {
        let bin_op = match op {
            "+=" => PrimOp::Add,
            "-=" => PrimOp::Sub,
            "*=" => PrimOp::Mul,
            "/=" => PrimOp::Div,
            _ => PrimOp::Add,
        };
        if cur_flt || rhs.is_float {
            let fop = match op {
                "+=" => PrimOp::FAdd,
                "-=" => PrimOp::FSub,
                "*=" => PrimOp::FMul,
                "/=" => PrimOp::FDiv,
                _ => PrimOp::FAdd,
            };
            prim(
                fop,
                vec![
                    promote_if_needed(cur, cur_flt, true),
                    promote_if_needed(rhs.expr, rhs.is_float, true),
                ],
            )
        } else {
            prim(bin_op, vec![cur, rhs.expr])
        }
    }

    fn resolve_class_by_parts(&self, parts: &[String]) -> Option<String> {
        if parts.is_empty() {
            return None;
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
        None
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
    }

    fn extract_def_param_classes(&self, dpc: &CstNode) -> Vec<Option<String>> {
        dpc.find_all("DefTermParam")
            .into_iter()
            .filter_map(|dp| {
                let p = dp.child_rule("Param")?;
                let _ = p.child_rule("Id")?;
                Some(
                    p.child_rule("ParamType")
                        .and_then(|pt| self.resolve_type_class_sym(pt)),
                )
            })
            .collect()
    }

    fn lower_module_patdef(
        &mut self,
        _stat: &CstNode,
        _def: &CstNode,
        pd: &CstNode,
    ) -> Result<(), String> {
        let rhs = if let Some(b) = pd.child_rule("Body") {
            self.lower_body(b, &BTreeMap::new(), &BTreeSet::new())?
        } else {
            TypedExpr::scalar(unit())
        };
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
            for raw in names {
                let sym = qualified_symbol(&self.module_path, &raw);
                let sv = self.fresh.fresh("_mps");
                let mut s2 = BTreeSet::new();
                s2.insert(sv.clone());
                let raw_c = raw.clone();
                let arm: PatArm<'_> = (
                    pat.clone(),
                    None,
                    Box::new(move |pat_env, _, _| {
                        pat_env.get(&raw_c).map(var).unwrap_or_else(unit)
                    }),
                );
                let extract =
                    compile_pat_arms(&sv, vec![arm], &BTreeMap::new(), &s2, &mut self.fresh);
                let init_sym = format!("{sym}{VAL_INIT_SUFFIX}");
                self.funcs.push(simple_fn(
                    &init_sym,
                    false,
                    Vec::new(),
                    let_in(sv, app(&pat_sym, Vec::new()), extract),
                ));
                self.funcs
                    .push(simple_fn(sym, true, Vec::new(), app(init_sym, Vec::new())));
            }
        }
        Ok(())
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
                let rhs = if let Some(b) = pd.child_rule("Body") {
                    self.lower_body(b, env, &init_scope)?
                } else {
                    TypedExpr::scalar(unit())
                };
                let mut is_flt = rhs.is_float;
                if let Some(t) = pd.child_rule("Type")
                    && is_float_type_text(&t.collect_text())
                {
                    is_flt = true;
                }
                let init_clo = self.lift_closure(vec![init_v], rhs.expr, scope);
                let cell = self.fresh.fresh(&format!("_lz_{}", clean_sym(raw)));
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
                    expr: body,
                    is_float: tail.is_float,
                    is_array: tail.is_array,
                    is_str: tail.is_str,
                    class_sym: tail.class_sym,
                });
            }
        }

        let rhs = if let Some(b) = pd.child_rule("Body") {
            self.lower_body(b, env, scope)?
        } else {
            TypedExpr::scalar(unit())
        };
        let mut is_flt = rhs.is_float;
        let mut cls_sym = rhs.class_sym.clone();
        if let Some(t) = pd.child_rule("Type") {
            if is_float_type_text(&t.collect_text()) {
                is_flt = true;
            }
            if cls_sym.is_none() {
                cls_sym = self.resolve_type_class_sym(t);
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
                    expr: let_in(vn, bind_val, tail.expr),
                    is_float: tail.is_float,
                    is_array: tail.is_array,
                    is_str: tail.is_str,
                    class_sym: tail.class_sym,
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
                let expr = lets
                    .into_iter()
                    .rev()
                    .fold(tail.expr, |acc, (k, v)| let_in(k, v, acc));
                return Ok(TypedExpr {
                    expr,
                    is_float: tail.is_float,
                    is_array: tail.is_array,
                    is_str: tail.is_str,
                    class_sym: tail.class_sym,
                });
            }
        }

        if let Some(p2) = pd.child_rule("Pattern2") {
            let pat = self.lower_pattern2(p2)?;
            let sv = self.fresh.fresh("_ps");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let env_c = env.clone();
            let rest_vec: Vec<CstNode> = rest.iter().map(|n| (*n).clone()).collect();
            let sub = self.snapshot();
            let arm: PatArm<'_> = (
                pat,
                None,
                Box::new(move |pat_env, pat_scope, fr| {
                    let mut env2 = env_c;
                    for (raw, pv) in pat_env {
                        env2.insert(
                            raw.clone(),
                            Binding::Val {
                                var: pv.clone(),
                                is_float: false,
                                is_array: false,
                            },
                        );
                    }
                    let rest_refs: Vec<&CstNode> = rest_vec.iter().collect();
                    let res = sub.clone_and_lower_block(&rest_refs, &env2, pat_scope);
                    let expr_res = res.as_ref().map(|t| t.expr.clone()).map_err(|e| e.clone());
                    sub.finish_arm(fr, expr_res, unit())
                }),
            );
            let match_e = compile_pat_arms(&sv, vec![arm], &BTreeMap::new(), &s2, &mut self.fresh);
            self.drain_arms()?;
            return Ok(TypedExpr::scalar(let_in(sv, rhs.expr, match_e)));
        }

        self.lower_block_stats(rest, env, scope)
    }

    fn clone_and_lower_block(
        &self,
        stats: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut sub = self.snapshot();
        let res = sub.lower_block_stats(stats, env, scope);
        self.arm.funcs.borrow_mut().extend(sub.funcs);
        self.arm.ctors.borrow_mut().extend(sub.ctors.ctors);
        res
    }

    fn build_class_member_env(
        &self,
        _class_sym: &str,
        this_var: &str,
        self_alias: Option<&str>,
        lin: &[String],
    ) -> (BTreeMap<String, Binding>, BTreeSet<String>) {
        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        scope.insert(this_var.to_owned());
        env.insert(
            "this".to_owned(),
            Binding::Val {
                var: this_var.to_owned(),
                is_float: false,
                is_array: false,
            },
        );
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
                    },
                );
            }
            for m in &meta.methods {
                env.insert(
                    m.name.clone(),
                    Binding::InstanceMethod {
                        name: m.name.clone(),
                        ret_float: m.ret_float,
                    },
                );
            }
        }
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
        if meta.kind == ClassKind::CaseClass && meta.has_body_defs {
            self.lower_case_class_methods(&meta, cd)?;
        }
        if !meta.emits_class_runtime() {
            return Ok(());
        }
        let lin = linearized_ancestors(&sym, &self.class_metas);
        self.lower_template_impl(&meta, &lin, cd, &[])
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
        let arity = meta.ctor_params.len();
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
            env.insert(
                "this".to_owned(),
                Binding::Val {
                    var: this_v.clone(),
                    is_float: false,
                    is_array: false,
                },
            );
            let mut fbinds = Vec::with_capacity(arity);
            for f in &meta.ctor_params {
                let fv = self.fresh.fresh(&format!("_{}", clean_sym(&f.name)));
                scope.insert(fv.clone());
                env.insert(
                    f.name.clone(),
                    Binding::Val {
                        var: fv.clone(),
                        is_float: f.is_float,
                        is_array: f.is_array,
                    },
                );
                fbinds.push(fv);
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
            let prev_cls = self.current_class.replace(meta.symbol.clone());
            let prev_this = self.current_this.replace(this_v.clone());
            let body_e = self.lower_body(body_n, &env, &scope)?.expr;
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
            self.funcs.push(simple_fn(
                format!("{}__{mname}", meta.symbol),
                true,
                pnames,
                wrapped,
            ));
        }
        Ok(())
    }

    fn lower_enum_decl(&mut self, ed: &CstNode) -> Result<(), String> {
        let Some(enum_name) = ed.child_rule("Id").map(node_id_text) else {
            return Ok(());
        };
        let enum_sym = qualified_symbol(&self.module_path, &enum_name);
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
            env.insert(
                "this".to_owned(),
                Binding::Val {
                    var: this_v.clone(),
                    is_float: false,
                    is_array: false,
                },
            );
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
            let prev_cls = self.current_class.replace(enum_sym.clone());
            let prev_this = self.current_this.replace(this_v);
            let body_e = self.lower_body(body_n, &env, &scope)?.expr;
            self.current_class = prev_cls;
            self.current_this = prev_this;
            self.funcs.push(simple_fn(
                format!("{enum_sym}__{mname}"),
                true,
                pnames,
                body_e,
            ));
        }
        self.leave_module(outer);
        Ok(())
    }

    fn lower_object_method_impl(
        &mut self,
        obj_sym: &str,
        dd: &CstNode,
    ) -> Result<FrontendFunc, String> {
        let name = dd
            .child_rule("Id")
            .map(node_id_text)
            .ok_or("def missing Id")?;
        let sym = format!("{obj_sym}__{name}__impl");
        let this_v = self.fresh.fresh("_this");
        let lin = linearized_ancestors(obj_sym, &self.class_metas);
        let (mut env, mut scope) = self.build_class_member_env(obj_sym, &this_v, None, &lin);
        self.var_classes.insert(this_v.clone(), obj_sym.to_owned());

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
        let prev_cls = self.current_class.replace(obj_sym.to_owned());
        let prev_this = self.current_this.replace(this_v);
        let body = if let Some(b) = dd.child_rule("Body") {
            self.lower_body(b, &env, &scope)?.expr
        } else {
            unit()
        };
        self.current_class = prev_cls;
        self.current_this = prev_this;
        Ok(simple_fn(sym, true, pnames, body))
    }

    fn lower_object_instance(
        &mut self,
        meta: &ScalaClassMeta,
        obj: &CstNode,
    ) -> Result<(), String> {
        let lin = linearized_ancestors(&meta.symbol, &self.class_metas);
        self.lower_ctor_args_fn(&meta.symbol, obj, &[])?;
        self.funcs.push(simple_fn(
            format!("{}__body_init", meta.symbol),
            true,
            vec!["_this".to_owned()],
            unit(),
        ));
        let inst_expr = self.build_inst_expr(&meta.symbol, &lin, Vec::new(), &[]);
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
        let parent_refs: Vec<Vec<String>> = parent_apps.iter().map(|(_, p)| p.clone()).collect();
        let tstats = template_stats_from_body_container(nb);
        let (body_fields, methods, has_body_defs) = collect_template_members(&tstats);

        // Capture outer `Val` / `MutCell` locals as hidden constructor parameters on the anon class.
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
                _ => {}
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
            })
            .collect();

        let anon_meta = ScalaClassMeta {
            symbol: anon_sym.clone(),
            module_path: self.module_path.clone(),
            kind: ClassKind::Class,
            parent_refs,
            ctor_params,
            body_fields,
            methods,
            enum_cases: Vec::new(),
            has_body_defs,
        };

        // Compute linearization using parent_refs + temporary meta insertion.
        let mut metas_owned = (*self.class_metas).clone();
        metas_owned.insert(anon_sym.clone(), anon_meta.clone());
        let prev_metas = std::mem::replace(&mut self.class_metas, Rc::new(metas_owned));
        let lin = linearized_ancestors(&anon_sym, &self.class_metas);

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
        self.lower_ctor_args_fn(&meta.symbol, node, extra_env)?;
        self.lower_body_init_fn(meta, lin, &tstats, self_alias.as_deref(), extra_env)?;
        if meta.kind == ClassKind::Class {
            let mut pvars = Vec::with_capacity(meta.ctor_params.len());
            for cp in &meta.ctor_params {
                pvars.push(self.fresh.fresh(&format!("_cp_{}", clean_sym(&cp.name))));
            }
            let body =
                self.build_inst_expr(&meta.symbol, lin, pvars.iter().map(var).collect(), &[]);
            self.funcs.push(simple_fn(
                format!("{}__new", meta.symbol),
                true,
                pvars,
                body,
            ));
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
        let body = self.build_inst_expr(&meta.symbol, lin, pvars.iter().map(var).collect(), &[]);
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
                env.insert(k.clone(), b.clone());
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
            let prev_cls = self.current_class.replace(meta.symbol.clone());
            let prev_this = self.current_this.replace(this_v);
            let body_e = self.lower_body(body_n, &env, &scope)?.expr;
            self.current_class = prev_cls;
            self.current_this = prev_this;
            self.funcs.push(simple_fn(
                format!("{}__{mname}", meta.symbol),
                true,
                pnames,
                body_e,
            ));
        }
        Ok(())
    }

    fn lower_ctor_args_fn(
        &mut self,
        sym: &str,
        node: &CstNode,
        _extra_env: &[(String, Binding)],
    ) -> Result<(), String> {
        let meta = self.class_metas.get(sym).cloned();
        let ctor_params = meta.map(|m| m.ctor_params).unwrap_or_default();
        let this_v = self.fresh.fresh("_this");
        let mut pnames = vec![this_v.clone()];
        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        scope.insert(this_v.clone());
        let mut stmts = Vec::new();
        for cp in &ctor_params {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&cp.name)));
            pnames.push(pv.clone());
            scope.insert(pv.clone());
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
        for (ca, parts) in parent_constr_apps(node) {
            if let Some(psym) = self.resolve_class_by_parts(&parts)
                && let Some(pmeta) = self.class_metas.get(&psym).cloned()
                && pmeta.emits_class_runtime()
            {
                let mut pargs = Vec::new();
                if let Some(pa) = ca.child_rule("ParArgumentExprs") {
                    pargs = self.extract_parens_exprs(pa, &env, &scope)?;
                }
                let expected = pmeta.ctor_params.len();
                let mut call_args = vec![var(&this_v)];
                call_args.extend(pargs.into_iter().take(expected).map(|a| a.expr));
                while call_args.len() < 1 + expected {
                    call_args.push(unit());
                }
                stmts.push(app(format!("{psym}__ctor_args"), call_args));
            }
        }
        self.current_class = prev_cls;
        self.current_this = prev_this;

        let body = stmts.into_iter().rev().fold(unit(), |acc, s| {
            let tmp = self.fresh.fresh("_ca");
            let_in(tmp, s, acc)
        });
        self.funcs
            .push(simple_fn(format!("{sym}__ctor_args"), true, pnames, body));
        Ok(())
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
        let mut stmts = Vec::new();
        for cp in &meta.ctor_params {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&cp.name)));
            pnames.push(pv.clone());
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
                    },
                );
            }
        }
        let prev_cls = self.current_class.replace(meta.symbol.clone());
        let prev_this = self.current_this.replace(this_v.clone());
        for (ca, parts) in parent_constr_apps(nb) {
            if let Some(psym) = self.resolve_class_by_parts(&parts)
                && let Some(pmeta) = self.class_metas.get(&psym).cloned()
                && pmeta.emits_class_runtime()
            {
                let mut pargs = Vec::new();
                if let Some(pa) = ca.child_rule("ParArgumentExprs") {
                    pargs = self.extract_parens_exprs(pa, &env, &scope)?;
                }
                let expected = pmeta.ctor_params.len();
                let mut call_args = vec![var(&this_v)];
                call_args.extend(pargs.into_iter().take(expected).map(|a| a.expr));
                while call_args.len() < 1 + expected {
                    call_args.push(unit());
                }
                stmts.push(app(format!("{psym}__ctor_args"), call_args));
            }
        }
        self.current_class = prev_cls;
        self.current_this = prev_this;

        let body = stmts.into_iter().rev().fold(unit(), |acc, s| {
            let tmp = self.fresh.fresh("_aca");
            let_in(tmp, s, acc)
        });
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
            env.insert(k.clone(), b.clone());
        }
        self.var_classes.insert(this_v.clone(), meta.symbol.clone());
        let prev_cls = self.current_class.replace(meta.symbol.clone());
        let prev_this = self.current_this.replace(this_v.clone());

        let mut stmts = Vec::new();
        for ts in tstats {
            let Some(def) = ts.child_rule("Def") else {
                continue;
            };
            let Some(pd) = def.child_rule("PatDef") else {
                continue;
            };
            let is_lazy = stat_has_keyword(ts, "lazy");
            let Some(body_n) = pd.child_rule("Body") else {
                continue;
            };
            if is_lazy {
                for fname in patdef_bound_names(pd) {
                    let body_e = self.lower_body(body_n, &env, &scope)?.expr;
                    self.funcs.push(simple_fn(
                        format!("{}__{VAL_INIT_SUFFIX}_{fname}", meta.symbol),
                        false,
                        vec![this_v.clone()],
                        body_e,
                    ));
                }
                continue;
            }
            let rhs = self.lower_body(body_n, &env, &scope)?;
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
                    let mut set_seq = unit();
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

        let body = stmts.into_iter().rev().fold(unit(), |acc, s| {
            let tmp = self.fresh.fresh("_bi");
            let_in(tmp, s, acc)
        });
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
        _extra: &[String],
    ) -> FrontendExpr {
        // 1. Allocate `RefNew` cells for every field across `lin`.
        let mut cells: Vec<(String, String, bool, bool)> = Vec::new(); // (owner, fname, is_lazy, is_var)
        for anc_sym in lin.iter().rev() {
            let Some(meta) = self.class_metas.get(anc_sym) else {
                continue;
            };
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

        // 2. Build vtable closure dispatching on integer `method_key` (base to derived so overrides win).
        let mid_v = self.fresh.fresh("_mid");
        let mut vt_entries: BTreeMap<u32, FrontendExpr> = BTreeMap::new();
        let metas_rc = self.class_metas.clone();

        for anc_sym in lin.iter().rev() {
            let Some(meta) = metas_rc.get(anc_sym) else {
                continue;
            };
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
                    self.lift_closure(vec![t_p], prim(PrimOp::RefGet, vec![var(&cv)]), &cell_scope)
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
                    let fn_sym = qualified_symbol(
                        &meta
                            .module_path
                            .child(anc_sym.rsplit("__").next().unwrap_or(anc_sym)),
                        &f.name,
                    );
                    let clo = self.lift_closure(vec![tp], app(&fn_sym, Vec::new()), &cell_scope);
                    vt_entries.insert(vt_key_method(&f.name), clo);
                }
            }
            for m in &meta.methods {
                if !m.is_abstract {
                    let fn_sym = if meta.kind == ClassKind::Object {
                        format!("{anc_sym}__{}__impl", m.name)
                    } else {
                        format!("{anc_sym}__{}", m.name)
                    };
                    vt_entries.insert(
                        vt_key_method(&m.name),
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

        let vt_body = vt_entries.into_iter().fold(unit(), |acc, (key, clo)| {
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
            app(format!("{sym}__ctor_args"), call_args),
            init_seq,
        );
        let with_inst = let_in(
            &inst_v,
            make_con(TAG_INST, "_Inst", vec![vt_clo, int(ctor_hash(sym) as i64)]),
            with_ctor,
        );
        cells
            .into_iter()
            .rev()
            .fold(with_inst, |acc, (owner, fname, is_lazy, _)| {
                let cv = cell_vars[&(owner, fname)].clone();
                let init_val = if is_lazy {
                    make_con(TAG_NONE, "None", Vec::new())
                } else {
                    unit()
                };
                let_in(cv, prim(PrimOp::RefNew, vec![init_val]), acc)
            })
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
        let sym = qualified_symbol(&self.module_path, &name);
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
        for (idx, (pname, is_flt, is_arr)) in params_info.into_iter().enumerate() {
            let v = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            if let Some(Some(csym)) = param_class_names.get(idx) {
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
        if let Some(t) = dd.child_rule("Type")
            && let Some(csym) = self.resolve_type_class_sym(t)
        {
            self.fn_ret_class.insert(sym.clone(), csym);
        }
        let body = if let Some(b) = dd.child_rule("Body") {
            self.lower_body(b, &env, &scope)?.expr
        } else {
            unit()
        };
        Ok(simple_fn(sym, true, pnames, body))
    }

    fn lower_body(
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
            let arm = self.build_case_arm(ec, env)?;
            let empty_pat_env = BTreeMap::new();
            let match_e = compile_pat_arms(&sv, vec![arm], &empty_pat_env, &s2, &mut self.fresh);
            self.drain_arms()?;
            return Ok(TypedExpr::scalar(self.lift_closure(
                vec![sv],
                match_e,
                scope,
            )));
        }
        Ok(TypedExpr::scalar(unit()))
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
            return Ok(TypedExpr::scalar(unit()));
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

                // Collect captures without knowing self-caps yet: lower first with temporary empty caps,
                // then rewrite self calls inside body once free vars are discovered!
                let self_bind_tmp = Binding::LocalFn {
                    sym: lifted_sym.clone(),
                    caps: Vec::new(),
                    ret_float,
                };
                inner_env.insert(raw_name.clone(), self_bind_tmp);

                let tmp_body = if let Some(b) = dd.child_rule("Body") {
                    self.lower_body(b, &inner_env, &inner_scope)?.expr
                } else {
                    unit()
                };

                let mut body_bound = BTreeSet::new();
                for pv in &raw_param_vars {
                    body_bound.insert(pv.clone());
                }
                let mut fvs = BTreeSet::new();
                collect_free_vars(&tmp_body, &body_bound, &mut fvs);
                let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();

                // Re-lower with actual `caps` if non-empty so recursive calls forward captures!
                let final_body = if caps.is_empty() {
                    tmp_body
                } else {
                    inner_env.insert(
                        raw_name.clone(),
                        Binding::LocalFn {
                            sym: lifted_sym.clone(),
                            caps: caps.clone(),
                            ret_float,
                        },
                    );
                    if let Some(b) = dd.child_rule("Body") {
                        self.lower_body(b, &inner_env, &inner_scope)?.expr
                    } else {
                        unit()
                    }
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
                expr: let_in(tmp, head.expr, tail.expr),
                is_float: tail.is_float,
                is_array: tail.is_array,
                is_str: tail.is_str,
                class_sym: tail.class_sym,
            });
        }

        self.lower_block_stats(rest, env, scope)
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(fp) = node.child_rule("FunParams")
            && let Some(body) = node.child_rule("Body")
        {
            let mut env2 = env.clone();
            let mut scope2 = scope.clone();
            let pnames = extract_fun_param_names(fp);
            let mut pvars = Vec::with_capacity(pnames.len());
            for p in pnames {
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&p)));
                env2.insert(
                    p,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: false,
                        is_array: false,
                    },
                );
                scope2.insert(pv.clone());
                pvars.push(pv);
            }
            let body_e = self.lower_body(body, &env2, &scope2)?.expr;
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body_e, scope)));
        }
        if let Some(e1) = node.child_rule("Expr1") {
            return self.lower_expr1(e1, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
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
            let try_body = if let Some(b0) = bodies.first() {
                self.lower_body(b0, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            let after_catch = if let Some(ct) = e1.child_rule("Catches")
                && let Some(cb) = ct.child_rule("CatchBody")
            {
                let ex_v = self.fresh.fresh("_ex");
                let mut s2 = scope.clone();
                s2.insert(ex_v.clone());
                let handler_e = self.lower_catch_body(cb, &ex_v, env, &s2)?;
                TypedExpr {
                    expr: try_catch(try_body.expr, ex_v, handler_e),
                    is_float: try_body.is_float,
                    is_array: try_body.is_array,
                    is_str: try_body.is_str,
                    class_sym: try_body.class_sym,
                }
            } else {
                try_body
            };
            return Ok(after_catch);
        }
        if e1.has_token("throw") {
            let arg = if let Some(b) = e1.child_rule("Body") {
                self.lower_body(b, env, scope)?.expr
            } else {
                int(1)
            };
            return Ok(TypedExpr::scalar(throw_expr(arg)));
        }
        if e1.has_token("return") {
            if let Some(b) = e1.child_rule("Body") {
                return self.lower_body(b, env, scope);
            }
            return Ok(TypedExpr::scalar(unit()));
        }
        if let Some(pf) = e1.child_rule("PostfixExpr") {
            // Assignment: PostfixExpr '=' Body
            if let Some(rhs_body) = e1.child_rule("Body") {
                let rhs = self.lower_body(rhs_body, env, scope)?;
                return self.lower_assign_target(pf, rhs, env, scope);
            }
            if let Some(inf) = pf.child_rule("InfixExpr") {
                return self.lower_infix_expr(inf, env, scope);
            }
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_assign_target(
        &mut self,
        pf: &CstNode,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(inf) = pf.child_rule("InfixExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let Some(pre) = inf.child_rule("PrefixExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let Some(se) = pre.child_rule("SimpleExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let Some(se0) = se.child_rule("SimpleExpr0") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let tails = se.child_rules("SimpleExprTail");
        if tails.is_empty()
            && let Some(sr) = se0.child_rule("SimpleRef")
            && let Some(id) = sr.child_rule("Id").map(node_id_text)
        {
            match env.get(&id) {
                Some(Binding::MutCell { cell, .. }) => {
                    return Ok(TypedExpr::scalar(prim(
                        PrimOp::RefSet,
                        vec![var(cell), rhs.expr],
                    )));
                }
                Some(Binding::InstanceField {
                    name, is_var: true, ..
                }) => {
                    if let Some(this_v) = self.current_this.as_deref() {
                        return Ok(TypedExpr::scalar(vt_call(
                            var(this_v),
                            vt_key_setter(name),
                            vec![rhs.expr],
                            Vec::new(),
                            &mut self.fresh,
                        )));
                    }
                }
                _ => {
                    if let Some(n) = self.resolve_name(&id, is_value_kind, se0)?
                        && self
                            .val_metas
                            .get(&n.symbol)
                            .is_some_and(|v| v.0 == ScalaValKind::Var)
                    {
                        return Ok(TypedExpr::scalar(perform(
                            None,
                            format!("{}{VAL_SET_OP_SUFFIX}", n.symbol),
                            vec![rhs.expr],
                        )));
                    }
                }
            }
        }
        // `obj.field = rhs` or `Module.varField = rhs`
        if tails.len() == 1
            && tails[0].has_token(".")
            && let Some(id_n) = tails[0].child_rule("Id")
        {
            let field = node_id_text(id_n);
            if let Some(sr) = se0.child_rule("SimpleRef")
                && let Some(base_id) = sr.child_rule("Id").map(node_id_text)
                && !env.contains_key(&base_id)
                && let Some((n, used)) =
                    self.resolve_qualified(&[base_id, field.clone()], is_value_kind)
                && used == 2
                && self
                    .val_metas
                    .get(&n.symbol)
                    .is_some_and(|v| v.0 == ScalaValKind::Var)
            {
                return Ok(TypedExpr::scalar(perform(
                    None,
                    format!("{}{VAL_SET_OP_SUFFIX}", n.symbol),
                    vec![rhs.expr],
                )));
            }
            let recv = self.lower_simple_expr0(se0, env, scope)?;
            return Ok(TypedExpr::scalar(vt_call(
                recv.expr,
                vt_key_setter(&field),
                vec![rhs.expr],
                Vec::new(),
                &mut self.fresh,
            )));
        }
        // arr(i) = val
        if tails.len() == 1
            && let Some(args_n) = tails[0].child_rule("ArgumentExprs")
        {
            let target = self.lower_simple_expr0(se0, env, scope)?;
            let idx_args = self.extract_arg_exprs(args_n, env, scope)?;
            if idx_args.len() == 1 {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArraySet,
                    vec![target.expr, idx_args[0].expr.clone(), rhs.expr],
                )));
            }
        }
        Ok(TypedExpr::scalar(unit()))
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
            bool_lit(false)
        };
        let bodies = ifr.child_rules("Body");
        let then_b = if ifr.child_rule("Expr").is_some() {
            bodies.first().copied()
        } else {
            bodies.get(1).copied()
        };
        let then_t = match then_b {
            Some(b) => self.lower_body(b, env, scope)?,
            None => TypedExpr::scalar(unit()),
        };
        let else_t = if let Some(ep) = ifr.child_rule("ElsePart")
            && let Some(eb) = ep.child_rule("Body")
        {
            self.lower_body(eb, env, scope)?
        } else {
            TypedExpr::scalar(unit())
        };
        Ok(TypedExpr {
            expr: if_else(cond, then_t.expr, else_t.expr),
            is_float: then_t.is_float || else_t.is_float,
            is_array: then_t.is_array || else_t.is_array,
            is_str: then_t.is_str || else_t.is_str,
            class_sym: then_t.class_sym.or(else_t.class_sym),
        })
    }

    fn lower_while_rest(
        &mut self,
        wr: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cond = if let Some(e) = wr.child_rule("Expr") {
            self.lower_expr(e, env, scope)?.expr
        } else if let Some(b0) = wr.child_rule("Body") {
            self.lower_body(b0, env, scope)?.expr
        } else {
            bool_lit(false)
        };
        let bodies = wr.child_rules("Body");
        let body_n = if wr.child_rule("Expr").is_some() {
            bodies.first().copied()
        } else {
            bodies.get(1).copied()
        };
        let body_e = match body_n {
            Some(b) => self.lower_body(b, env, scope)?.expr,
            None => unit(),
        };
        Ok(TypedExpr::scalar(while_loop(cond, body_e)))
    }

    fn lower_catch_body(
        &mut self,
        cb: &CstNode,
        ex_v: &str,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if let Some(be) = cb.child_rule("BlockExpr")
            && let Some(cc) = be.child_rule("CaseClauses")
        {
            return self.lower_match_cases(ex_v, cc, env, scope);
        }
        if let Some(ic) = cb.child_rule("IndentCases")
            && let Some(cc) = ic.child_rule("CaseClauses")
        {
            return self.lower_match_cases(ex_v, cc, env, scope);
        }
        if let Some(ec) = cb.child_rule("ExprCaseClause") {
            let arm = self.build_case_arm(ec, env)?;
            let empty_pat_env = BTreeMap::new();
            let e = compile_pat_arms(ex_v, vec![arm], &empty_pat_env, scope, &mut self.fresh);
            self.drain_arms()?;
            return Ok(e);
        }
        if let Some(b) = cb.child_rule("Body") {
            return Ok(self.lower_body(b, env, scope)?.expr);
        }
        Ok(int(0))
    }

    fn lower_infix_expr(
        &mut self,
        inf: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(first_pre) = inf.child_rule("PrefixExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let first = self.lower_prefix_expr(first_pre, env, scope)?;

        let mut rest: Vec<(String, TypedExpr)> = Vec::new();
        for tail in inf.child_rules("InfixTail") {
            let op = tail
                .child_rule("InfixOp")
                .map(|n| n.collect_text().trim().to_owned())
                .unwrap_or_default();
            let rhs = if let Some(pe) = tail.child_rule("PrefixExpr") {
                self.lower_prefix_expr(pe, env, scope)?
            } else if let Some(ca) = tail.child_rule("ColonArgument") {
                self.lower_colon_arg(ca, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            rest.push((op, rhs));
        }

        let mut base = if rest.is_empty() {
            first
        } else {
            // Compound assignments like `total += rhs`
            if rest.len() == 1 && matches!(rest[0].0.as_str(), "+=" | "-=" | "*=" | "/=") {
                return self.lower_compound_assign(
                    first_pre,
                    &rest[0].0,
                    rest[0].1.clone(),
                    env,
                    scope,
                );
            }
            let mut pos = 0;
            fold_infix(
                first,
                &rest,
                1,
                &mut pos,
                &scala_op_spec,
                &mut |l, op, r| combine_infix(l, op, r),
            )
        };

        // Match clauses after infix expr (`e match ...`)
        for mc in inf.child_rules("MatchClause") {
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let mut match_expr = int(0);
            if let Some(mcs) = mc.child_rule("MatchCases") {
                if let Some(cc) = mcs.child_rule("CaseClauses") {
                    match_expr = self.lower_match_cases(&sv, cc, env, &s2)?;
                } else if let Some(ic) = mcs.child_rule("IndentCases")
                    && let Some(cc) = ic.child_rule("CaseClauses")
                {
                    match_expr = self.lower_match_cases(&sv, cc, env, &s2)?;
                }
            }
            base = TypedExpr::scalar(let_in(sv, base.expr, match_expr));
        }

        Ok(base)
    }

    fn lower_compound_assign(
        &mut self,
        lhs_pre: &CstNode,
        op: &str,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(se) = lhs_pre.child_rule("SimpleExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let Some(se0) = se.child_rule("SimpleExpr0") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let bin_op = match op {
            "+=" => PrimOp::Add,
            "-=" => PrimOp::Sub,
            "*=" => PrimOp::Mul,
            "/=" => PrimOp::Div,
            _ => unreachable!(),
        };
        if se.child_rules("SimpleExprTail").is_empty()
            && let Some(sr) = se0.child_rule("SimpleRef")
            && let Some(id) = sr.child_rule("Id").map(node_id_text)
        {
            if let Some(Binding::MutCell { cell, is_float, .. }) = env.get(&id) {
                let cur = prim(PrimOp::RefGet, vec![var(cell)]);
                let combined = Self::combine_compound_op(op, cur, *is_float, rhs);
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![var(cell), combined],
                )));
            }
            if let Some(Binding::InstanceField {
                name,
                is_var: true,
                is_float,
                ..
            }) = env.get(&id)
                && let Some(this_v) = self.current_this.clone()
            {
                let cur_v = self.fresh.fresh("_fcur");
                let cur_get = vt_call(
                    var(&this_v),
                    vt_key_method(name),
                    Vec::new(),
                    Vec::new(),
                    &mut self.fresh,
                );
                let combined = Self::combine_compound_op(op, var(&cur_v), *is_float, rhs);
                let set_expr = vt_call(
                    var(&this_v),
                    vt_key_setter(name),
                    vec![combined],
                    Vec::new(),
                    &mut self.fresh,
                );
                return Ok(TypedExpr::scalar(let_in(cur_v, cur_get, set_expr)));
            }
            if !env.contains_key(&id)
                && let Some(n) = self.resolve_name(&id, is_value_kind, se0)?
                && let Some((vk, is_flt, _, _)) = self.val_metas.get(&n.symbol).copied()
                && vk == ScalaValKind::Var
            {
                let cur_v = self.fresh.fresh("_vcur");
                let get_expr =
                    perform(None, format!("{}{VAL_GET_OP_SUFFIX}", n.symbol), Vec::new());
                let combined = Self::combine_compound_op(op, var(&cur_v), is_flt, rhs);
                let set_expr = perform(
                    None,
                    format!("{}{VAL_SET_OP_SUFFIX}", n.symbol),
                    vec![combined],
                );
                return Ok(TypedExpr::scalar(let_in(cur_v, get_expr, set_expr)));
            }
        }
        let _ = (bin_op, scope);
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_prefix_expr(
        &mut self,
        pre: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(se) = pre.child_rule("SimpleExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let inner = self.lower_simple_expr(se, env, scope)?;
        if let Some(po) = pre.child_rule("PrefixOperator") {
            let op = po.collect_text();
            return Ok(match op.trim() {
                "-" => {
                    if inner.is_float {
                        TypedExpr::float(prim(PrimOp::FNeg, vec![inner.expr]))
                    } else {
                        TypedExpr::scalar(prim(PrimOp::Neg, vec![inner.expr]))
                    }
                }
                "!" => TypedExpr::scalar(if_else(inner.expr, bool_lit(false), bool_lit(true))),
                "~" => TypedExpr::scalar(prim(PrimOp::BitNot, vec![inner.expr])),
                _ => inner,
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
            return Ok(TypedExpr::scalar(unit()));
        };
        let tails = se.child_rules("SimpleExprTail");

        // Resolve dotted paths cleanly before dispatching calls / field access.
        let mut base_name_parts: Option<Vec<String>> = None;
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
                cur = Some(TypedExpr::scalar(call));
            } else if sr.child_rule("ClassQualifier").is_none()
                && !has_kw(sr, "this")
                && !has_kw(sr, "super")
                && let Some(id) = sr.child_rule("Id").map(node_id_text)
            {
                if let Some(b) = env.get(&id) {
                    // A local `def` or instance method called with its parameter lists is a
                    // direct/method call, not a closure (ADR 0063, ADR 0070).
                    if matches!(b, Binding::LocalFn { .. } | Binding::InstanceMethod { .. })
                        && starts_with_call
                    {
                        base_name_parts = Some(vec![id]);
                    } else {
                        cur = Some(self.eval_binding(b));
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
            if t.has_token("match")
                && let Some(mcs) = t.child_rule("MatchCases")
            {
                if let Some(parts) = base_name_parts.take() {
                    cur = Some(self.lower_name_value(&parts, env, se0)?);
                }
                let scrut = cur.take().ok_or("match tail on unresolved path")?.expr;
                let sv = self.fresh.fresh("_m");
                let mut s2 = scope.clone();
                s2.insert(sv.clone());
                let mut me = int(0);
                if let Some(cc) = mcs.child_rule("CaseClauses") {
                    me = self.lower_match_cases(&sv, cc, env, &s2)?;
                } else if let Some(ic) = mcs.child_rule("IndentCases")
                    && let Some(cc) = ic.child_rule("CaseClauses")
                {
                    me = self.lower_match_cases(&sv, cc, env, &s2)?;
                }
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
                    i += 1;
                    continue;
                }
                let recv = cur.take().ok_or("member access missing receiver")?;
                // Look ahead for ArgumentExprs (method call like s.charAt(i) or obj.add[Int](1)(2))
                let mut j = i + 1;
                while j < tails.len() && tails[j].child_rule("ExprTypeArgs").is_some() {
                    j += 1;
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
                    cur = Some(self.lower_method_call(recv, &member, args));
                    i = j;
                    continue;
                }
                // Property access (.length, ._1, .toInt, case class field, or 0-arg method/val)
                cur = Some(self.lower_property(recv, &member));
                i += 1;
                continue;
            }

            if let Some(args_n) = t.child_rule("ArgumentExprs") {
                let mut args = self.extract_arg_exprs(args_n, env, scope)?;
                if let Some(parts) = base_name_parts.take() {
                    // A `def` with several parameter lists takes the lists that follow as
                    // one call; with fewer lists, it is a function of the others (ADR 0063).
                    let shape = self.callee_shape(&parts, env, se0)?;
                    if let Some((arity, _)) = shape {
                        while args.len() < arity
                            && let Some(next) =
                                tails.get(i + 1).and_then(|n| n.child_rule("ArgumentExprs"))
                        {
                            args.extend(self.extract_arg_exprs(next, env, scope)?);
                            i += 1;
                        }
                    }
                    cur = Some(match shape {
                        Some((arity, lists)) if args.len() < arity => {
                            // Without the sizes of the lists, the closure could take the
                            // wrong arguments: an error, not a guess.
                            let rest = remaining_lists(lists.as_deref(), args.len(), arity)
                                .ok_or_else(|| unsupported_expression(t))?;
                            self.lower_partial_call(&parts, args, &rest, env, scope, se0)?
                        }
                        _ => self.lower_path_call(&parts, args, env, se0)?,
                    });
                } else if let Some(se0_sr) = se0.child_rule("SimpleRef")
                    && tails.len() == 1
                    && let Some(id_n) = se0_sr.child_rule("Id")
                {
                    let raw = node_id_text(id_n);
                    cur = Some(self.lower_path_call(&[raw], args, env, se0)?);
                } else {
                    let callee = cur.take().ok_or("call missing callee")?;
                    if callee.is_array && args.len() == 1 {
                        cur = Some(TypedExpr::scalar(prim(
                            PrimOp::ArrayGet,
                            vec![callee.expr, args[0].expr.clone()],
                        )));
                    } else {
                        let a_exprs = args.into_iter().map(|a| a.expr).collect();
                        cur = Some(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                            callee.expr,
                            a_exprs,
                        )));
                    }
                }
                i += 1;
                continue;
            }

            if t.child_rule("ExprTypeArgs").is_some() {
                i += 1;
                continue;
            }

            i += 1;
        }

        if let Some(parts) = base_name_parts {
            return self.lower_name_value(&parts, env, se0);
        }

        Ok(cur.unwrap_or_else(|| TypedExpr::scalar(unit())))
    }

    fn lower_simple_expr0(
        &mut self,
        se0: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(nb) = se0.child_rule("NewBody") {
            if nb.child_rule("TemplateBody").is_some() {
                return self.lower_anon_new_body(nb, env, scope);
            }
            if let Some(ca) = nb.child_rule("ConstrApp") {
                let ty_txt = ca
                    .child_rule("SimpleType1")
                    .map(|n| n.collect_text())
                    .unwrap_or_default();
                let args = if let Some(pa) = ca.child_rule("ParArgumentExprs") {
                    self.extract_parens_exprs(pa, env, scope)?
                } else {
                    Vec::new()
                };
                if ty_txt.starts_with("Array") {
                    let len = args
                        .into_iter()
                        .next()
                        .map(|a| a.expr)
                        .unwrap_or_else(|| int(0));
                    return Ok(TypedExpr::array(prim(PrimOp::ArrayNew, vec![len, int(0)])));
                }
                let ty_parts: Vec<String> = ty_txt
                    .split('[')
                    .next()
                    .unwrap_or_default()
                    .split('.')
                    .map(|p| p.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
                if let Some(csym) = self.resolve_class_by_parts(&ty_parts)
                    && let Some(meta) = self.class_metas.get(&csym)
                    && meta.emits_class_runtime()
                {
                    return Ok(TypedExpr::inst(
                        app(
                            format!("{csym}__new"),
                            args.into_iter().map(|a| a.expr).collect(),
                        ),
                        csym,
                    ));
                }
                if let Some((cname, tag, _)) = self.resolve_ctor(&ty_parts, ca)? {
                    return Ok(TypedExpr::inst(
                        make_con(
                            tag,
                            cname.clone(),
                            args.into_iter().map(|a| a.expr).collect(),
                        ),
                        cname,
                    ));
                }
                return Ok(TypedExpr::scalar(
                    args.into_iter()
                        .next()
                        .map(|a| a.expr)
                        .unwrap_or_else(|| int(1)),
                ));
            }
            return Ok(TypedExpr::scalar(int(1)));
        }

        if let Some(be) = se0.child_rule("BlockExpr") {
            return self.lower_block_expr(be, env, scope);
        }

        if let Some(lit) = se0.child_rule("Literal") {
            return lower_literal(lit);
        }

        if se0.has_token("(") {
            if let Some(eip) = se0.child_rule("ExprsInParens") {
                return self.lower_exprs_in_parens_value(eip, env, scope);
            }
            return Ok(TypedExpr::scalar(unit()));
        }

        if let Some(sr) = se0.child_rule("SimpleRef") {
            if has_kw(sr, "this") {
                if let Some(ref this_v) = self.current_this {
                    return Ok(TypedExpr {
                        expr: var(this_v),
                        is_float: false,
                        is_array: false,
                        is_str: false,
                        class_sym: self.current_class.clone(),
                    });
                }
                return Ok(TypedExpr::scalar(var("this")));
            }
            if has_kw(sr, "super") {
                if let Some(id_n) = sr.child_rules("Id").into_iter().last()
                    && let Some(ref cur_cls) = self.current_class.clone()
                    && let Some(ref this_v) = self.current_this.clone()
                {
                    let member = node_id_text(id_n);
                    return Ok(TypedExpr::scalar(vt_call(
                        var(this_v),
                        vt_key_super(cur_cls, &member),
                        Vec::new(),
                        Vec::new(),
                        &mut self.fresh,
                    )));
                }
                return Ok(TypedExpr::scalar(var("super")));
            }
            if let Some(id) = sr.child_rule("Id").map(node_id_text) {
                if id == "Nil" {
                    return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
                }
                if id == "None" {
                    return Ok(TypedExpr::scalar(make_con(TAG_NONE, "None", Vec::new())));
                }
                return self.lower_name_value(&[id], env, se0);
            }
        }

        Ok(TypedExpr::scalar(unit()))
    }

    fn eval_binding(&mut self, b: &Binding) -> TypedExpr {
        match b {
            Binding::Val {
                var: v,
                is_float,
                is_array,
            } => TypedExpr {
                expr: var(v),
                is_float: *is_float,
                is_array: *is_array,
                is_str: false,
                class_sym: self.var_classes.get(v).cloned(),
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
                class_sym: self.var_classes.get(cell).cloned(),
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
                                call_closure(var(init_clo), vec![unit()]),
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
                    class_sym: None,
                }
            }
            Binding::InstanceField {
                owner_sym,
                name,
                is_float,
                is_array,
                is_str,
                ..
            } => {
                let key = if owner_sym.starts_with("_cap_") {
                    vt_key_field_get(owner_sym.strip_prefix("_cap_").unwrap_or(owner_sym), name)
                } else {
                    vt_key_field_get(owner_sym, name)
                };
                let expr = if let Some(ref this_v) = self.current_this {
                    let raw_get =
                        vt_call(var(this_v), key, Vec::new(), Vec::new(), &mut self.fresh);
                    if owner_sym.starts_with("_cap_mut_") {
                        prim(PrimOp::RefGet, vec![raw_get])
                    } else {
                        raw_get
                    }
                } else {
                    unit()
                };
                TypedExpr {
                    expr,
                    is_float: *is_float,
                    is_array: *is_array,
                    is_str: *is_str,
                    class_sym: None,
                }
            }
            Binding::InstanceMethod { name, ret_float } => {
                let expr = if let Some(ref this_v) = self.current_this {
                    vt_call(
                        var(this_v),
                        vt_key_method(name),
                        Vec::new(),
                        Vec::new(),
                        &mut self.fresh,
                    )
                } else {
                    unit()
                };
                TypedExpr {
                    expr,
                    is_float: *ret_float,
                    is_array: false,
                    is_str: false,
                    class_sym: None,
                }
            }
            Binding::LocalFn {
                sym,
                caps,
                ret_float,
            } => {
                if caps.is_empty() {
                    TypedExpr {
                        expr: app(sym, Vec::new()),
                        is_float: *ret_float,
                        is_array: false,
                        is_str: false,
                        class_sym: None,
                    }
                } else {
                    TypedExpr::scalar(mimoid_lang_common::ir::closure(
                        sym,
                        caps.iter().map(var).collect(),
                    ))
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
            NameKind::Function { arity } if arity > 0 => {
                Some((arity, self.param_lists.get(&n.symbol).cloned()))
            }
            _ => None,
        }))
    }

    /// A call of `parts` with the first parameter lists only (ADR 0063): a closure that
    /// takes the next list and returns the closure of the list after it, and so on. The
    /// given arguments are evaluated once, before the closure is made.
    fn lower_partial_call(
        &mut self,
        parts: &[String],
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
        let mut body = self.lower_path_call(parts, call_args, env, node)?.expr;
        for (ps, sc) in list_params.into_iter().zip(scopes).rev() {
            body = self.lift_closure(ps, body, &sc);
        }
        Ok(TypedExpr::scalar(
            lets.into_iter()
                .rev()
                .fold(body, |acc, (v, e)| let_in(v, e, acc)),
        ))
    }

    fn lower_path_call(
        &mut self,
        parts: &[String],
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
        node: &CstNode,
    ) -> Result<TypedExpr, String> {
        if let [raw] = parts {
            if let Some(Binding::MutCell {
                cell,
                is_array: true,
                ..
            }) = env.get(raw)
                && args.len() == 1
            {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArrayGet,
                    vec![prim(PrimOp::RefGet, vec![var(cell)]), args[0].expr.clone()],
                )));
            }
            if let Some(Binding::Val {
                var: v,
                is_array: true,
                ..
            }) = env.get(raw)
                && args.len() == 1
            {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArrayGet,
                    vec![var(v), args[0].expr.clone()],
                )));
            }
            if let Some(Binding::Val { var: v, .. }) = env.get(raw) {
                return Ok(TypedExpr::scalar(call_closure(
                    var(v),
                    args.into_iter().map(|a| a.expr).collect(),
                )));
            }
            if let Some(Binding::InstanceMethod { name, ret_float }) = env.get(raw)
                && let Some(ref this_v) = self.current_this
            {
                let call = vt_call(
                    var(this_v),
                    vt_key_method(name),
                    args.into_iter().map(|a| a.expr).collect(),
                    Vec::new(),
                    &mut self.fresh,
                );
                return Ok(TypedExpr {
                    expr: call,
                    is_float: *ret_float,
                    is_array: false,
                    is_str: false,
                    class_sym: None,
                });
            }
            if let Some(Binding::LocalFn {
                sym,
                caps,
                ret_float,
            }) = env.get(raw)
            {
                let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                call_args.extend(args.into_iter().map(|a| a.expr));
                return Ok(TypedExpr {
                    expr: app(sym, call_args),
                    is_float: *ret_float,
                    is_array: false,
                    is_str: false,
                    class_sym: None,
                });
            }
            if let Some(n) = self.resolve_name(raw, any_kind, node)? {
                return Ok(self.apply_resolved(&n, args));
            }
        } else if let Some((n, used)) = self.resolve_qualified(parts, any_kind) {
            if used == parts.len() {
                return Ok(self.apply_resolved(&n, args));
            }
            // `M.v.p.m(args)`: member accesses on the value of `M.v`, then a method call.
            let mut recv = self.value_of_resolved(&n);
            for p in &parts[used..parts.len() - 1] {
                recv = self.lower_property(recv, p);
            }
            return Ok(self.lower_method_call(recv, &parts[parts.len() - 1], args));
        } else {
            // Check `Object.inheritedMethod(args)` for `object O extends T`
            for k in (1..parts.len()).rev() {
                if let Some(m) = self.resolve_module_ref(&parts[..k]) {
                    let obj_sym = qualified_symbol(&m, "");
                    let obj_sym = obj_sym.strip_suffix("__").unwrap_or(&obj_sym).to_owned();
                    if self.class_metas.get(&obj_sym).is_some_and(|cm| {
                        cm.kind == ClassKind::Object && !cm.parent_refs.is_empty()
                    }) {
                        let mut recv = TypedExpr::inst(
                            app(format!("{obj_sym}{OBJ_INST_SUFFIX}"), Vec::new()),
                            obj_sym,
                        );
                        for p in &parts[k..parts.len() - 1] {
                            recv = self.lower_property(recv, p);
                        }
                        return Ok(self.lower_method_call(recv, &parts[parts.len() - 1], args));
                    }
                }
            }
        }
        let joined = parts.join(".");
        self.lower_builtin_call(&joined, args)
            .ok_or_else(|| unresolved_at(node, &joined))
    }

    /// The builtin functions and constructors the lowering knows by name, or `None`.
    fn lower_builtin_call(&mut self, joined: &str, args: Vec<TypedExpr>) -> Option<TypedExpr> {
        match joined {
            "println"
            | "Console.println"
            | "Predef.println"
            | "scala.Console.println"
            | "scala.Predef.println" => {
                let arg_e = match args.into_iter().next() {
                    Some(a) if a.is_str => a.expr,
                    Some(a) if a.is_float => prim(
                        PrimOp::IntToStr,
                        vec![prim(PrimOp::FloatToInt, vec![a.expr])],
                    ),
                    Some(a) => prim(PrimOp::IntToStr, vec![a.expr]),
                    None => str_lit(""),
                };
                Some(TypedExpr::scalar(rt_println(arg_e, &mut self.fresh)))
            }
            "scala.math.abs" | "math.abs" => {
                let a = args.into_iter().next()?;
                if a.is_float {
                    return Some(TypedExpr::float(prim(PrimOp::FAbs, vec![a.expr])));
                }
                let av = self.fresh.fresh("_abs");
                let e = let_in(
                    &av,
                    a.expr,
                    if_else(
                        prim(PrimOp::Lt, vec![var(&av), int(0)]),
                        prim(PrimOp::Neg, vec![var(&av)]),
                        var(&av),
                    ),
                );
                Some(TypedExpr::scalar(e))
            }
            "scala.math.round" | "math.round" => {
                let a = args.into_iter().next()?;
                let rv = self.fresh.fresh("_rnd");
                let e = let_in(
                    &rv,
                    a.expr,
                    if_else(
                        prim(PrimOp::FGe, vec![var(&rv), float_lit(0.0)]),
                        prim(
                            PrimOp::FloatToInt,
                            vec![prim(PrimOp::FAdd, vec![var(&rv), float_lit(0.5)])],
                        ),
                        prim(
                            PrimOp::FloatToInt,
                            vec![prim(PrimOp::FSub, vec![var(&rv), float_lit(0.5)])],
                        ),
                    ),
                );
                Some(TypedExpr::scalar(e))
            }
            "Some" if args.len() == 1 => Some(TypedExpr::scalar(make_con(
                TAG_SOME,
                "Some",
                args.into_iter().map(|a| a.expr).collect(),
            ))),
            _ => None,
        }
    }

    fn lower_method_call(
        &mut self,
        recv: TypedExpr,
        method: &str,
        args: Vec<TypedExpr>,
    ) -> TypedExpr {
        if method == "charAt" && args.len() == 1 && recv.class_sym.is_none() {
            return TypedExpr::scalar(prim(
                PrimOp::StrByteAt,
                vec![recv.expr, args[0].expr.clone()],
            ));
        }
        if method == "apply" && recv.is_array && args.len() == 1 {
            return TypedExpr::scalar(prim(
                PrimOp::ArrayGet,
                vec![recv.expr, args[0].expr.clone()],
            ));
        }
        let arg_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
        if let Some(ref csym) = recv.class_sym
            && let Some(meta) = self.class_metas.get(csym).cloned()
        {
            if meta.kind == ClassKind::Enum
                && meta
                    .methods
                    .iter()
                    .any(|m| m.name == method && !m.is_abstract)
            {
                let mut call_args = vec![recv.expr];
                call_args.extend(arg_exprs);
                return TypedExpr::scalar(app(format!("{csym}__{method}"), call_args));
            }
            if meta.kind == ClassKind::CaseClass
                && meta
                    .methods
                    .iter()
                    .any(|m| m.name == method && !m.is_abstract)
            {
                let mut call_args = vec![recv.expr];
                call_args.extend(arg_exprs);
                return TypedExpr::scalar(app(format!("{csym}__{method}"), call_args));
            }
        }
        if recv.class_sym.is_some() || self.all_class_members.contains(method) {
            let mut extra_alts = Vec::new();
            if let Some(ecands) = self.enum_by_method.get(method) {
                for (esym, csym, tag, arity) in ecands {
                    let binds: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_ef")).collect();
                    let scrut_var = self.fresh.fresh("_escr");
                    let recon = make_con(*tag, csym.clone(), binds.iter().map(var).collect());
                    let mut call_args = vec![var(&scrut_var)];
                    call_args.extend(arg_exprs.iter().cloned());
                    extra_alts.push(FrontendAlt {
                        tag: *tag,
                        ctor_name: csym.clone(),
                        bindings: binds,
                        body: let_in(
                            &scrut_var,
                            recon,
                            app(format!("{esym}__{method}"), call_args),
                        ),
                    });
                }
            }
            return TypedExpr::scalar(vt_call(
                recv.expr,
                vt_key_method(method),
                arg_exprs,
                extra_alts,
                &mut self.fresh,
            ));
        }
        TypedExpr::scalar(recv.expr)
    }

    fn lower_property(&mut self, recv: TypedExpr, prop: &str) -> TypedExpr {
        if prop == "length" && (recv.is_array || recv.is_str || recv.class_sym.is_none()) {
            return TypedExpr::scalar(if recv.is_array {
                prim(PrimOp::ArrayLen, vec![recv.expr])
            } else {
                prim(PrimOp::StrLen, vec![recv.expr])
            });
        }
        if prop == "toInt" && recv.class_sym.is_none() {
            return TypedExpr::scalar(if recv.is_float {
                prim(PrimOp::FloatToInt, vec![recv.expr])
            } else {
                recv.expr
            });
        }
        if prop == "toDouble" && recv.class_sym.is_none() {
            return TypedExpr::float(if recv.is_float {
                recv.expr
            } else {
                prim(PrimOp::IntToFloat, vec![recv.expr])
            });
        }
        if prop == "toString" && recv.class_sym.is_none() {
            return TypedExpr::text(if recv.is_str {
                recv.expr
            } else if recv.is_float {
                prim(
                    PrimOp::IntToStr,
                    vec![prim(PrimOp::FloatToInt, vec![recv.expr])],
                )
            } else {
                prim(PrimOp::IntToStr, vec![recv.expr])
            });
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
            return TypedExpr::scalar(case_expr(recv.expr, alts, None));
        }
        // Known static enum / case class method without parens (e.g. `E.A.code`)
        if let Some(ref csym) = recv.class_sym
            && let Some(meta) = self.class_metas.get(csym).cloned()
        {
            if meta.kind == ClassKind::Enum
                && meta
                    .methods
                    .iter()
                    .any(|m| m.name == prop && !m.is_abstract)
            {
                return TypedExpr::scalar(app(format!("{csym}__{prop}"), vec![recv.expr]));
            }
            if meta.kind == ClassKind::CaseClass
                && meta
                    .methods
                    .iter()
                    .any(|m| m.name == prop && !m.is_abstract)
            {
                return TypedExpr::scalar(app(format!("{csym}__{prop}"), vec![recv.expr]));
            }
        }
        let mut extra_alts = Vec::new();
        // Case class field access
        if let Some(cands) = self.field_accessors.get(prop) {
            for (cname, tag, arity, idx) in cands {
                let binds: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_cf")).collect();
                let body = var(&binds[*idx]);
                extra_alts.push(FrontendAlt {
                    tag: *tag,
                    ctor_name: cname.clone(),
                    bindings: binds,
                    body,
                });
            }
        }
        // Enum methods when receiver static type is not tracked
        if let Some(ecands) = self.enum_by_method.get(prop) {
            for (esym, csym, tag, arity) in ecands {
                let binds: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_ef")).collect();
                let scrut_var = self.fresh.fresh("_escr");
                let recon = make_con(*tag, csym.clone(), binds.iter().map(var).collect());
                extra_alts.push(FrontendAlt {
                    tag: *tag,
                    ctor_name: csym.clone(),
                    bindings: binds,
                    body: let_in(
                        &scrut_var,
                        recon,
                        app(format!("{esym}__{prop}"), vec![var(&scrut_var)]),
                    ),
                });
            }
        }
        if recv.class_sym.is_some() || self.all_class_members.contains(prop) {
            return TypedExpr::scalar(vt_call(
                recv.expr,
                vt_key_method(prop),
                Vec::new(),
                extra_alts,
                &mut self.fresh,
            ));
        }
        if !extra_alts.is_empty() {
            return TypedExpr::scalar(case_expr(recv.expr, extra_alts, None));
        }
        TypedExpr::scalar(recv.expr)
    }

    fn lower_exprs_in_parens_value(
        &mut self,
        eip: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = self.extract_expr_in_parens_items(eip, env, scope)?;
        match items.len() {
            0 => Ok(TypedExpr::scalar(unit())),
            1 => Ok(items.into_iter().next().unwrap()),
            n => {
                let (tag, cname) = match n {
                    2 => (TAG_TUPLE2, "_Tuple2"),
                    3 => (TAG_TUPLE3, "_Tuple3"),
                    4 => (TAG_TUPLE4, "_Tuple4"),
                    other => {
                        let name = format!("_Tuple{other}");
                        let tag = self.ctors.get_or_register(&name, other);
                        return Ok(TypedExpr::scalar(make_con(
                            tag,
                            name,
                            items.into_iter().map(|i| i.expr).collect(),
                        )));
                    }
                };
                Ok(TypedExpr::scalar(make_con(
                    tag,
                    cname,
                    items.into_iter().map(|i| i.expr).collect(),
                )))
            }
        }
    }

    fn extract_arg_exprs(
        &mut self,
        args_node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        // Every kind of argument list is lowered: an unknown node is an error (ADR 0063).
        match args_node.children.iter().find(|c| !c.is_token) {
            Some(pa) if pa.kind == "ParArgumentExprs" => self.extract_parens_exprs(pa, env, scope),
            Some(be) if be.kind == "BlockExpr" => Ok(vec![self.lower_block_expr(be, env, scope)?]),
            Some(other) => Err(unsupported_expression(other)),
            None => Ok(Vec::new()),
        }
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
            return Ok(TypedExpr::scalar(unit()));
        };
        let blk = bb
            .child_rule("BraceStats")
            .and_then(|bs| bs.child_rule("Block"));
        let Some(ls) = bb.child_rule("LambdaStart") else {
            return match blk {
                Some(blk) => self.lower_block(blk, env, scope),
                None => Ok(TypedExpr::scalar(unit())),
            };
        };
        let Some(fp) = ls.child_rule("FunParams") else {
            return Err(unsupported_expression(ls));
        };
        let mut env2 = env.clone();
        let mut scope2 = scope.clone();
        let mut pvars = Vec::new();
        for p in extract_fun_param_names(fp) {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&p)));
            env2.insert(
                p,
                Binding::Val {
                    var: pv.clone(),
                    is_float: false,
                    is_array: false,
                },
            );
            scope2.insert(pv.clone());
            pvars.push(pv);
        }
        let body = match blk {
            Some(blk) => self.lower_block(blk, &env2, &scope2)?.expr,
            None => unit(),
        };
        Ok(TypedExpr::scalar(self.lift_closure(pvars, body, scope)))
    }

    fn extract_parens_exprs(
        &mut self,
        pa: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        if let Some(eip) = pa.child_rule("ExprsInParens") {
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
            if let Some(e) = item.child_rule("Expr") {
                out.push(self.lower_expr(e, env, scope)?);
            } else if let Some(pf) = item.child_rule("PostfixExpr")
                && let Some(inf) = pf.child_rule("InfixExpr")
            {
                out.push(self.lower_infix_expr(inf, env, scope)?);
            }
        }
        Ok(out)
    }

    fn lower_colon_arg(
        &mut self,
        ca: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(b) = ca.child_rule("Body") {
            return self.lower_body(b, env, scope);
        }
        if let Some(blk) = ca.child_rule("Block") {
            return self.lower_block(blk, env, scope);
        }
        if let Some(cc) = ca.child_rule("CaseClauses") {
            return self.lower_case_clauses_fn(cc, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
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
        let body = self.lower_match_cases(&sv, cc, env, &s2)?;
        Ok(TypedExpr::scalar(self.lift_closure(vec![sv], body, scope)))
    }

    fn lower_match_cases(
        &mut self,
        sv: &str,
        cc: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let mut clauses = Vec::new();
        collect_list_nodes(cc, "CaseClause", "CaseMore", "CaseClauses", &mut clauses);
        let mut arms = Vec::with_capacity(clauses.len());
        for cl in clauses {
            arms.push(self.build_case_arm(cl, env)?);
        }
        let empty_pat_env = BTreeMap::new();
        let e = compile_pat_arms(sv, arms, &empty_pat_env, scope, &mut self.fresh);
        self.drain_arms()?;
        Ok(e)
    }

    fn build_case_arm(
        &mut self,
        cl: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Result<PatArm<'static>, String> {
        let pat = if let Some(pn) = cl.child_rule("Pattern") {
            self.lower_pattern(pn)?
        } else {
            Pat::Wild
        };
        let cb_cloned = cl.child_rule("CaseBody").cloned();
        let body_cloned = cl.child_rule("Body").cloned();
        let outer_env = env.clone();
        let tmpl = self.snapshot();

        let guard_node = cl
            .child_rule("Guard")
            .and_then(|g| g.child_rule("PostfixExpr"))
            .and_then(|pf| pf.child_rule("InfixExpr"))
            .cloned();

        let guard_cb = guard_node.map(|gn| {
            let oe = outer_env.clone();
            let tmpl2 = tmpl.snapshot();
            Box::new(
                move |p_env: &BTreeMap<String, String>,
                      p_scope: &BTreeSet<String>,
                      fr: &mut Fresh| {
                    let mut sub = LowerCtx {
                        fresh: fr.clone(),
                        ..tmpl2
                    };
                    let env2 = with_pattern_vars(oe, p_env);
                    let res = sub.lower_infix_expr(&gn, &env2, p_scope).map(|t| t.expr);
                    sub.finish_arm(fr, res, bool_lit(false))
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
                let env2 = with_pattern_vars(outer_env, p_env);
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
                        Ok(unit())
                    } else {
                        sub.lower_block_stats(&all_stats, &env2, p_scope)
                            .map(|t| t.expr)
                    }
                } else if let Some(ref bn) = body_cloned {
                    sub.lower_body(bn, &env2, p_scope).map(|t| t.expr)
                } else {
                    Ok(unit())
                };
                sub.finish_arm(fr, res, unit())
            }),
        ))
    }

    fn lower_pattern(&mut self, pn: &CstNode) -> Result<Pat, String> {
        let p1s = pn.child_rules("Pattern1");
        let mut iter = p1s.into_iter().map(|p1| self.lower_pattern1(p1));
        let first = iter.next().transpose()?.unwrap_or(Pat::Wild);
        iter.try_fold(first, |acc, next| {
            Ok(Pat::Or(Box::new(acc), Box::new(next?)))
        })
    }

    fn lower_pattern1(&mut self, p1: &CstNode) -> Result<Pat, String> {
        if let Some(pv) = p1.child_rule("PatVar") {
            let txt = pv.collect_text();
            return Ok(if txt == "_" { Pat::Wild } else { Pat::Var(txt) });
        }
        if let Some(p2) = p1.child_rule("Pattern2") {
            return self.lower_pattern2(p2);
        }
        if let Some(tok) = p1.child_rules("IntegerLiteral").into_iter().next()
            && let Ok(v) = parse_int_text(&tok.text)
        {
            return Ok(Pat::Int(v));
        }
        Ok(Pat::Wild)
    }

    fn lower_pattern2(&mut self, p2: &CstNode) -> Result<Pat, String> {
        let ip = p2
            .child_rule("InfixPattern")
            .ok_or("Pattern2 missing InfixPattern")?;
        let inner = self.lower_infix_pattern(ip)?;
        if p2.has_token("@")
            && let Some(id_n) = p2.child_rule("Id")
        {
            return Ok(Pat::As(node_id_text(id_n), Box::new(inner)));
        }
        Ok(inner)
    }

    fn lower_infix_pattern(&mut self, ip: &CstNode) -> Result<Pat, String> {
        let sps = ip.child_rules("SimplePattern");
        let ops = ip.child_rules("InfixOp");
        if ops.is_empty() {
            return match sps.first() {
                Some(sp) => self.lower_simple_pattern(sp),
                None => Ok(Pat::Wild),
            };
        }
        let mut pats: Vec<Pat> = sps
            .into_iter()
            .map(|sp| self.lower_simple_pattern(sp))
            .collect::<Result<Vec<_>, _>>()?;
        // Infix pattern like `q :: rest` (right-associative `::`)
        let mut cur = pats.pop().unwrap_or(Pat::Wild);
        while let Some(lhs) = pats.pop() {
            cur = Pat::Con {
                ctor: "_Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![lhs, cur],
            };
        }
        Ok(cur)
    }

    fn lower_simple_pattern(&mut self, sp: &CstNode) -> Result<Pat, String> {
        if let Some(lit) = sp.child_rule("Literal") {
            let te = lower_literal(lit)?;
            return Ok(match &te.expr {
                FrontendExpr::IntLit(n) => Pat::Int(*n),
                FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
                _ => Pat::Wild,
            });
        }
        if sp.has_token("(") {
            if let Some(tps) = sp.child_rule("TuplePatterns") {
                let items: Vec<Pat> = tps
                    .child_rules("TuplePattern")
                    .into_iter()
                    .filter_map(|tp| tp.child_rule("Pattern"))
                    .map(|p| self.lower_pattern(p))
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(match items.len() {
                    0 => Pat::Wild,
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
            return Ok(Pat::Wild);
        }
        if let Some(sp1) = sp.child_rule("SimplePattern1") {
            let mut parts = Vec::new();
            if let Some(sr) = sp1.child_rule("SimpleRef")
                && let Some(id) = sr.child_rule("Id")
            {
                parts.push(node_id_text(id));
            }
            for id in sp1.child_rules("Id") {
                parts.push(node_id_text(id));
            }
            let arg_pats: Vec<Pat> = if let Some(ap) = sp.child_rule("ArgumentPatterns")
                && let Some(ps) = ap.child_rule("Patterns")
            {
                ps.child_rules("PatternItem")
                    .into_iter()
                    .filter_map(|pi| pi.child_rule("Pattern"))
                    .map(|p| self.lower_pattern(p))
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                Vec::new()
            };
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
            // ADR 0052: a constructor pattern names a constructor in scope.
            if let Some((cname, tag, _)) = self.resolve_ctor(&parts, sp1)? {
                return Ok(Pat::Con {
                    ctor: cname,
                    tag,
                    args: arg_pats,
                });
            }
            if parts.len() == 1 && parts[0] == "Some" {
                return Ok(Pat::Con {
                    ctor: "Some".to_owned(),
                    tag: TAG_SOME,
                    args: arg_pats,
                });
            }
            return Err(unresolved_at(sp1, &parts.join(".")));
        }
        Ok(Pat::Wild)
    }

    fn lift_closure(
        &mut self,
        params: Vec<String>,
        body: FrontendExpr,
        outer_scope: &BTreeSet<String>,
    ) -> FrontendExpr {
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

fn scala_op_spec(op: &str) -> (u8, bool) {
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

fn promote_if_needed(e: FrontendExpr, is_flt: bool, want_flt: bool) -> FrontendExpr {
    if want_flt && !is_flt {
        prim(PrimOp::IntToFloat, vec![e])
    } else {
        e
    }
}

fn combine_infix(l: TypedExpr, op: &str, r: TypedExpr) -> TypedExpr {
    match op {
        "&&" => TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false))),
        "||" => TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr)),
        "::" => TypedExpr::scalar(make_con(TAG_CONS, "_Cons", vec![l.expr, r.expr])),
        "+" if l.is_str || r.is_str => {
            let ls = if l.is_str {
                l.expr
            } else if l.is_float {
                prim(
                    PrimOp::IntToStr,
                    vec![prim(PrimOp::FloatToInt, vec![l.expr])],
                )
            } else {
                prim(PrimOp::IntToStr, vec![l.expr])
            };
            let rs = if r.is_str {
                r.expr
            } else if r.is_float {
                prim(
                    PrimOp::IntToStr,
                    vec![prim(PrimOp::FloatToInt, vec![r.expr])],
                )
            } else {
                prim(PrimOp::IntToStr, vec![r.expr])
            };
            TypedExpr::text(prim(PrimOp::Append, vec![ls, rs]))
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
                class_sym: None,
            }
        }
        "%" => TypedExpr::scalar(prim(PrimOp::Mod, vec![l.expr, r.expr])),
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
            TypedExpr::scalar(prim(prim_op, vec![le, re]))
        }
        "&" => TypedExpr::scalar(prim(PrimOp::BitAnd, vec![l.expr, r.expr])),
        "|" => TypedExpr::scalar(prim(PrimOp::BitOr, vec![l.expr, r.expr])),
        "^" => TypedExpr::scalar(prim(PrimOp::BitXor, vec![l.expr, r.expr])),
        "<<" => TypedExpr::scalar(prim(PrimOp::Shl, vec![l.expr, r.expr])),
        ">>" => TypedExpr::scalar(prim(PrimOp::AShr, vec![l.expr, r.expr])),
        ">>>" => TypedExpr::scalar(prim(PrimOp::LShr, vec![l.expr, r.expr])),
        _ => TypedExpr::scalar(l.expr),
    }
}

fn lower_literal(lit: &CstNode) -> Result<TypedExpr, String> {
    let txt = lit.collect_text();
    let trimmed = txt.trim();
    if trimmed == "true" {
        return Ok(TypedExpr::scalar(bool_lit(true)));
    }
    if trimmed == "false" {
        return Ok(TypedExpr::scalar(bool_lit(false)));
    }
    if trimmed == "null" {
        return Ok(TypedExpr::scalar(int(0)));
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
        return Ok(TypedExpr::float(float_lit(if neg { -v } else { v })));
    }
    if let Some(tok) = find_token_kind(lit, "IntegerLiteral") {
        let neg = trimmed.starts_with('-');
        let v = parse_int_text(&tok.text)?;
        return Ok(TypedExpr::scalar(int(if neg { -v } else { v })));
    }
    if let Some(tok) = find_token_kind(lit, "CharacterLiteral") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        let decoded = unescape_string(inner);
        let code = decoded.chars().next().map(|c| c as i64).unwrap_or(0);
        return Ok(TypedExpr::scalar(int(code)));
    }
    if let Some(tok) = find_token_kind(lit, "StringLiteral") {
        let s = if let Some(inner) = tok
            .text
            .strip_prefix("\"\"\"")
            .and_then(|x| x.strip_suffix("\"\"\""))
        {
            inner.to_owned()
        } else if let Some(inner) = tok.text.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
            unescape_string(inner)
        } else {
            tok.text.clone()
        };
        return Ok(TypedExpr::text(str_lit(s)));
    }
    Ok(TypedExpr::scalar(int(0)))
}

fn find_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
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
    let clean: String = s
        .chars()
        .filter(|c| *c != '_' && !matches!(c, 'l' | 'L'))
        .collect();
    if let Some(hex) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        i64::from_str_radix(hex, 16).map_err(|e| format!("bad hex '{s}': {e}"))
    } else if let Some(bin) = clean
        .strip_prefix("0b")
        .or_else(|| clean.strip_prefix("0B"))
    {
        i64::from_str_radix(bin, 2).map_err(|e| format!("bad bin '{s}': {e}"))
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

fn node_id_text(id: &CstNode) -> String {
    let t = id.collect_text();
    let trimmed = t.trim();
    trimmed
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .unwrap_or(trimmed)
        .to_owned()
}

fn stat_has_keyword(n: &CstNode, kw: &str) -> bool {
    n.children.iter().any(|c| c.is_token && c.text == kw)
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
fn has_kw(node: &CstNode, kw: &str) -> bool {
    node.children.iter().any(|c| {
        if c.is_token {
            let t = c.text.trim();
            t == kw || (kw == "super" && (t == "super." || t.starts_with("super.")))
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

fn template_stats_from_body_container(node: &CstNode) -> Vec<&CstNode> {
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

fn collect_list_nodes<'a>(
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

fn extract_def_params(dpc: &CstNode) -> Vec<(String, bool, bool)> {
    let mut out = Vec::new();
    for dp in dpc.find_all("DefTermParam") {
        if let Some(p) = dp.child_rule("Param")
            && let Some(id) = p.child_rule("Id")
        {
            let name = node_id_text(id);
            let ty_txt = p
                .child_rule("ParamType")
                .map(|pt| pt.collect_text())
                .unwrap_or_default();
            let is_flt = is_float_type_text(&ty_txt);
            let is_arr = ty_txt.contains("Array[");
            out.push((name, is_flt, is_arr));
        }
    }
    out
}

fn extract_fun_param_names(fp: &CstNode) -> Vec<String> {
    if let Some(bs) = fp.child_rule("Bindings") {
        let mut out = Vec::new();
        for b in bs.find_all("Binding") {
            if let Some(id) = b.child_rule("Id") {
                out.push(node_id_text(id));
            } else if b.has_token("_") {
                out.push("_".to_owned());
            }
        }
        return out;
    }
    if let Some(id) = fp.child_rule("Id") {
        return vec![node_id_text(id)];
    }
    if fp.has_token("_") {
        return vec!["_".to_owned()];
    }
    Vec::new()
}
