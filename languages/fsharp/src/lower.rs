//! CST -> `FrontendCoreModule` lowering for F# via `libpeghs` (`FSharp.hpeg`).

use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms, fold_infix};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, case_expr, clean_sym, float_lit, if_else, int, let_in,
    make_con, make_mimoid_entry, make_module, prim, rt_println, simple_fn, str_lit, throw_expr,
    try_catch, unescape_string, unit, var, while_loop,
};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind, generated_symbol,
    qualified_symbol,
};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar, unknown_module, unsupported_declaration};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

const FSHARP_GRAMMAR: &str = include_str!("../grammar/FSharp.hpeg");
const FSHARP_TRIVIA: &[&str] = &["Ws", "LineComment", "BlockComment", "Directive"];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE3: u32 = 105;
const TAG_TUPLE4: u32 = 106;

/// Root namespaces of the .NET and F# standard libraries. An `open` of one of them, or of a
/// namespace or module under them, is skipped instead of reported as an unknown module until
/// a later ADR adds the standard library (ADR 0052).
pub const STDLIB_ROOTS: &[&str] = &["System", "Microsoft", "FSharp"];

/// FSharp.Core modules that are opened by their short name (`open List`). An `open` of one
/// of them is skipped like [`STDLIB_ROOTS`] (ADR 0052). A module among the inputs with the
/// same name takes precedence.
pub const STDLIB_MODULES: &[&str] = &[
    "Array",
    "Array2D",
    "Array3D",
    "Array4D",
    "Async",
    "Checked",
    "Event",
    "ExtraTopLevelOperators",
    "LanguagePrimitives",
    "Lazy",
    "List",
    "Map",
    "Observable",
    "Operators",
    "Option",
    "Printf",
    "Result",
    "Seq",
    "Set",
    "String",
    "ValueOption",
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

/// The F# frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse: |src| parse(&src.text),
    collect_interface: |src, cst, idx| collect_interface(&src.path, cst, idx),
    compile_source: |src, cst, idx, is_entry, env| {
        compile_source(&src.path, cst, idx, is_entry, env)
    },
    dump_cst,
    compile_library: None,
};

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
    let mut modules = Vec::new();
    for scope in file_scopes(path, cst) {
        collect_module(
            &scope.path,
            &scope.decls,
            scope.auto_open,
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
    input_index: usize,
    out: &mut Vec<ModuleEntry>,
) {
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
    let names = functions.chain(ctors).collect();
    out.push(ModuleEntry {
        auto_open,
        ..ModuleEntry::new(module.clone(), names)
    });
    for (name, inner, inner_auto_open) in decls.iter().filter_map(|d| nested_module(d)) {
        collect_module(
            &module.child(&name),
            &inner,
            inner_auto_open,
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
    let scopes = file_scopes(path, cst);
    let module = scopes
        .first()
        .map_or_else(|| module_path_from_path(path), |s| s.path.clone());
    let mut ctx = LowerCtx::new(module, input_index, Rc::new(env.clone()));
    ctx.lower_file(cst, &scopes, is_entry)?;
    let ctors = ctx.ctors.borrow().clone();
    let funcs = ctx.funcs.take();
    Ok(make_module("fsharp", ctors, funcs))
}

/// A top-level namespace or module of a file and its declarations (ADR 0056).
struct FileScope<'a> {
    path: ModulePath,
    decls: Vec<&'a CstNode>,
    auto_open: bool,
}

/// The namespaces of a file (`namespace global` is the root path), its `module A.B` header,
/// or, for a file with neither, the implicit module of the capitalized file stem (ADR 0056).
fn file_scopes<'a>(path: &Path, root: &'a CstNode) -> Vec<FileScope<'a>> {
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
fn module_path_from_path(path: &Path) -> ModulePath {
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
fn nested_module(d: &CstNode) -> Option<(String, Vec<&CstNode>, bool)> {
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
    format!(
        "{}:{}: unresolved name `{name}`",
        node.span.start.line, node.span.start.column
    )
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
    LocalFn {
        sym: String,
        caps: Vec<String>,
        ret_float: bool,
        arity: usize,
    },
}

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_float: bool,
    is_array: bool,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_array: false,
        }
    }

    fn array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
        }
    }
}

#[derive(Debug, Clone)]
struct RecordDef {
    ctor: String,
    tag: u32,
    fields: Vec<String>,
}

/// What a name outside the local scope resolves to (ADR 0052).
#[derive(Debug, Clone)]
enum Resolved {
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

/// A case of an active pattern of this module (ADR 0063).
#[derive(Debug, Clone)]
struct ActiveCase {
    /// The symbol of the function that the `let (|A|B|) x = ...` defines.
    fn_sym: String,
    /// The parameters of the function; the last is the value that is matched.
    params: usize,
    /// The constructor of the case, or `None` for a partial pattern `(|A|_|)`, whose
    /// function returns `Some` or `None`.
    ctor: Option<(String, u32, usize)>,
}

/// The clauses of a match that are compiled together (ADR 0063): ordinary patterns over the
/// matched value, or the cases of one active pattern over the value its function returns.
struct ClauseGroup<'a> {
    /// The function and its arguments before the matched value.
    active: Option<(String, Vec<FrontendExpr>)>,
    clauses: Vec<(Pat, &'a CstNode)>,
}

#[derive(Clone)]
struct LowerCtx {
    /// Shared with match-arm sub-contexts so that the constructors they register are kept.
    ctors: Rc<RefCell<CtorRegistry>>,
    funcs: Rc<RefCell<Vec<FrontendFunc>>>,
    fresh: Fresh,
    /// Constructors of this module: source name (`C` and `Type.C`) -> `(symbol, tag, arity)`
    known_ctors: BTreeMap<String, (String, u32, usize)>,
    /// Record definitions indexed by record name + field accessors
    records: Vec<RecordDef>,
    field_accessors: BTreeMap<String, Vec<(String, u32, usize, usize)>>,
    /// Return float metadata for known module functions
    fn_ret_float: BTreeMap<String, bool>,
    /// Parameter count for known functions (excluding lifted closure captures)
    fn_arities: BTreeMap<String, usize>,
    /// The cases of the active patterns of this module, by case name (ADR 0063).
    active_cases: BTreeMap<String, ActiveCase>,
    module_path: ModulePath,
    input_index: usize,
    /// Top-level functions and values of this module.
    module_fns: BTreeSet<String>,
    /// Names of this module that are not visible from other modules (`private`).
    private_names: BTreeSet<String>,
    entry_target: Option<String>,
    /// Names of all inputs (ADR 0052).
    env: Rc<NameEnv>,
    /// Modules and namespaces brought in by `open`, in order; a later one shadows an earlier
    /// one.
    opens: Vec<ModulePath>,
    /// The first error raised while lowering a match arm or guard, whose callbacks cannot
    /// return one.
    error: Rc<RefCell<Option<String>>>,
}

impl LowerCtx {
    fn new(module_path: ModulePath, input_index: usize, env: Rc<NameEnv>) -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("_Cons", TAG_CONS, 2);
        ctors.register_fixed("None", TAG_NONE, 0);
        ctors.register_fixed("Some", TAG_SOME, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);

        Self {
            ctors: Rc::new(RefCell::new(ctors)),
            funcs: Rc::new(RefCell::new(Vec::new())),
            fresh: Fresh::with_prefix(generated_symbol(&module_path, input_index, "")),
            known_ctors: BTreeMap::new(),
            records: Vec::new(),
            field_accessors: BTreeMap::new(),
            fn_ret_float: BTreeMap::new(),
            fn_arities: BTreeMap::new(),
            active_cases: BTreeMap::new(),
            module_path,
            input_index,
            module_fns: BTreeSet::new(),
            private_names: BTreeSet::new(),
            entry_target: None,
            env,
            opens: Vec::new(),
            error: Rc::new(RefCell::new(None)),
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

    /// Lower the namespace or module `path` with `decls` (ADR 0056). Its names, union cases
    /// and `open`s end with it; those of the enclosing modules stay visible through the name
    /// environment.
    fn lower_module(
        &mut self,
        path: ModulePath,
        decls: &[&CstNode],
        is_entry: bool,
    ) -> Result<(), String> {
        let saved_path = std::mem::replace(&mut self.module_path, path);
        let saved_fns = std::mem::take(&mut self.module_fns);
        let saved_ctors = std::mem::take(&mut self.known_ctors);
        let saved_private = std::mem::take(&mut self.private_names);
        let saved_active = self.active_cases.clone();
        let saved_records = self.records.clone();
        let saved_accessors = self.field_accessors.clone();
        let saved_opens = self.opens.len();
        // Pass 1: register types & function symbols so forward/mutual references resolve cleanly.
        self.register_decls(decls);
        let res = self.lower_decls(decls, is_entry);
        self.module_path = saved_path;
        self.module_fns = saved_fns;
        self.known_ctors = saved_ctors;
        self.private_names = saved_private;
        self.active_cases = saved_active;
        self.records = saved_records;
        self.field_accessors = saved_accessors;
        self.opens.truncate(saved_opens);
        res
    }

    /// Pass 2: lower bindings (ADR 0051).
    /// Lowered: `let`, nested `module M =` (ADR 0056). No-code: `open` (resolved, ADR 0052),
    /// `#` directives, `val` signatures, attributes alone, and `type` without member bodies
    /// (registered in pass 1). Everything else, a module abbreviation included, is an
    /// unsupported declaration.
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
                "TypeDefns" => ensure_no_member_bodies(item)?,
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
                _ => return Err(unsupported_declaration(item)),
            }
        }
        Ok(())
    }

    /// Pass 1: register the types, union cases, records and top-level `let` names of a
    /// module's declarations.
    fn register_decls(&mut self, decls: &[&CstNode]) {
        for d in decls {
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
                            if is_private(b) {
                                self.private_names.insert(fname.clone());
                            }
                            self.module_fns.insert(fname.clone());
                            let sym = self.top_sym(&fname);
                            self.fn_ret_float.insert(sym.clone(), ret_f);
                            self.fn_arities.insert(sym.clone(), params.len());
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
            .map(|n| n.collect_text().trim().to_owned())
            .unwrap_or_default();
        let type_private = is_private(td);
        if let Some(rhs) = td.child_rule("TypeDefnRhs")
            && let Some(tba) = rhs.child_rule("TypeBodyAt")
            && let Some(tr) = tba.child_rule("TypeRepr")
        {
            let repr_private = type_private || is_private(tba);
            let mut ucs = tr.find_all("UnionCase");
            // A single case without a bar, `type t = T of int`, is the `TypeRepr` itself.
            if ucs.is_empty() && tr.has_token("of") && tr.child_rule("UnionFields").is_some() {
                ucs.push(tr);
            }
            if !ucs.is_empty() {
                for uc in ucs {
                    let Some(cname_tok) = find_first_token_kind(uc, "IdentText") else {
                        continue;
                    };
                    let cname = cname_tok.text.clone();
                    let arity = uc
                        .child_rule("UnionFields")
                        .map(|uf| uf.child_rules("UnionField").len())
                        .unwrap_or(0);
                    // ADR 0052: a union case is qualified by the module path, and its tag is
                    // the hash of the qualified symbol.
                    let sym = self.top_sym(&cname);
                    let tag = self.ctors.borrow_mut().get_or_register(&sym, arity);
                    let entry = (sym, tag, arity);
                    let mut names = vec![cname.clone()];
                    if !tname.is_empty() {
                        names.push(format!("{tname}.{cname}"));
                    }
                    for name in names {
                        self.active_cases.remove(&name);
                        if repr_private || is_private(uc) {
                            self.private_names.insert(name.clone());
                        }
                        self.known_ctors.insert(name, entry.clone());
                    }
                }
            } else if let Some(rr) = tr.child_rule("RecordRepr")
                && let Some(rfa) = rr.child_rule("RecordFieldsAt")
            {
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
                self.records.push(RecordDef {
                    ctor,
                    tag,
                    fields: fnames,
                });
            }
        }
    }

    /// `open A.B`: push the module or namespace and then its `[<AutoOpen>]` modules (ADR
    /// 0056), skip a standard-library one, or report an unknown module (ADR 0052). `open type
    /// T` brings static members only and is skipped.
    fn open_module(&mut self, decl: &CstNode) -> Result<(), String> {
        let Some(li) = decl.child_rule("LongIdent") else {
            return Ok(());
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
    fn auto_opened(&self, path: &ModulePath) -> Vec<ModulePath> {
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
    fn resolve_module_ref(&self, qual: &[String], namespaces: bool) -> Option<ModulePath> {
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
        std::iter::once(ModulePath(qual.to_vec()))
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
            NameKind::Module => return None,
        })
    }

    /// A union case, function or value of this module, private ones included.
    fn lookup_own(&self, name: &str) -> Option<Resolved> {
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
    fn resolve_name(&self, path: &[String]) -> Option<Resolved> {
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

    /// Resolve a constructor in a pattern or expression, then the builtin `None` and `Some`.
    fn resolve_ctor(&self, path: &[String]) -> Option<(String, u32, usize)> {
        match self.resolve_name(path) {
            Some(Resolved::Ctor { sym, tag, arity }) => Some((sym, tag, arity)),
            Some(Resolved::Func { .. }) => None,
            None => match path {
                [n] if n == "None" => Some(("None".to_owned(), TAG_NONE, 0)),
                [n] if n == "Some" => Some(("Some".to_owned(), TAG_SOME, 1)),
                _ => None,
            },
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
                expr: app(sym, Vec::new()),
                is_float: ret_float,
                is_array: false,
            },
            Resolved::Func { sym, .. } => {
                TypedExpr::scalar(mimoid_lang_common::ir::closure(sym, Vec::new()))
            }
        }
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
        let is_entry_pt = is_entry && (has_entry_attr || is_attr_entry || fname == "main");
        let sym = self.top_sym(&fname);
        self.fn_ret_float.insert(sym.clone(), ret_f);
        self.fn_arities.insert(sym.clone(), params.len());

        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        let mut pvars = Vec::with_capacity(params.len());
        for (pname, is_flt, is_arr) in params {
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
            pvars.push(pv);
        }
        let body = if let Some(blk) = b.child_rule("Block") {
            self.lower_block(blk, &env, &scope)?.expr
        } else {
            unit()
        };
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

    fn lower_block(
        &mut self,
        blk: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ba) = blk.child_rule("BlockAt") {
            return self.lower_block_at(ba, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_block_at(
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

        if let Some(te) = item.child_rule("TypedExpr") {
            let head = self.lower_typed_expr(te, env, scope)?;
            if rest.is_empty() {
                return Ok(head);
            }
            let tmp = self.fresh.fresh("_seq");
            let tail = self.lower_seq_items(rest, env, scope)?;
            return Ok(TypedExpr {
                expr: let_in(tmp, head.expr, tail.expr),
                is_float: tail.is_float,
                is_array: tail.is_array,
            });
        }

        self.lower_seq_items(rest, env, scope)
    }

    #[allow(clippy::type_complexity)]
    fn lower_let_at<'a>(
        &mut self,
        la: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        tail_fn: Box<
            dyn FnOnce(&mut Self, &BTreeMap<String, Binding>, &BTreeSet<String>) -> Result<TypedExpr, String>
                + 'a,
        >,
    ) -> Result<TypedExpr, String> {
        let mut env_after = env.clone();
        let scope_after = scope.clone();

        let bindings = la.child_rules("Binding");
        let mut fn_entries = Vec::new();
        let mut val_entries = Vec::new();
        for b in bindings {
            if is_fn_binding(b) {
                if let Some((fname, params, ret_f, _)) = parse_binding_head(b) {
                    fn_entries.push((b, fname, params, ret_f));
                }
            } else {
                val_entries.push(b);
            }
        }

        if !fn_entries.is_empty() {
            let mut placeholders = Vec::new();
            for (b, fname, params, ret_f) in &fn_entries {
                let sym = self.fresh.fresh(&clean_sym(fname));
                env_after.insert(
                    fname.clone(),
                    Binding::LocalFn {
                        sym: sym.clone(),
                        caps: Vec::new(),
                        ret_float: *ret_f,
                        arity: params.len(),
                    },
                );
                placeholders.push((*b, fname.clone(), params.clone(), *ret_f, sym));
            }
            for (b, fname, params, ret_f, sym) in placeholders {
                let mut inner_env = env_after.clone();
                let mut inner_scope = scope_after.clone();
                let mut raw_pvars = Vec::with_capacity(params.len());
                for (pname, is_flt, is_arr) in params {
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
                    raw_pvars.push(pv);
                }
                let tmp_body = if let Some(blk) = b.child_rule("Block") {
                    self.lower_block(blk, &inner_env, &inner_scope)?.expr
                } else {
                    unit()
                };
                let bound: BTreeSet<String> = raw_pvars.iter().cloned().collect();
                let mut fvs = BTreeSet::new();
                collect_free_vars(&tmp_body, &bound, &mut fvs);
                let caps: Vec<String> = fvs
                    .into_iter()
                    .filter(|v| scope_after.contains(v))
                    .collect();
                let final_body = if caps.is_empty() {
                    tmp_body
                } else {
                    env_after.insert(
                        fname.clone(),
                        Binding::LocalFn {
                            sym: sym.clone(),
                            caps: caps.clone(),
                            ret_float: ret_f,
                            arity: raw_pvars.len(),
                        },
                    );
                    inner_env.insert(
                        fname,
                        Binding::LocalFn {
                            sym: sym.clone(),
                            caps: caps.clone(),
                            ret_float: ret_f,
                            arity: raw_pvars.len(),
                        },
                    );
                    if let Some(blk) = b.child_rule("Block") {
                        self.lower_block(blk, &inner_env, &inner_scope)?.expr
                    } else {
                        unit()
                    }
                };
                let arity = raw_pvars.len();
                let mut full_params = caps.clone();
                full_params.extend(raw_pvars);
                self.fn_ret_float.insert(sym.clone(), ret_f);
                self.fn_arities.insert(sym.clone(), arity);
                self.funcs
                    .borrow_mut()
                    .push(simple_fn(sym, false, full_params, final_body));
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
            dyn FnOnce(&mut Self, &BTreeMap<String, Binding>, &BTreeSet<String>) -> Result<TypedExpr, String>
                + 'a,
        >,
    ) -> Result<TypedExpr, String> {
        let Some((&b, rest_vals)) = val_entries.split_first() else {
            return tail_fn(self, &env_after, &scope_after);
        };
        let is_mut = b.has_token("mutable");
        let rhs = if let Some(blk) = b.child_rule("Block") {
            self.lower_block(blk, eval_env, eval_scope)?
        } else {
            TypedExpr::scalar(unit())
        };
        let Some(pat_n) = b
            .child_rule("HeadPattern")
            .and_then(|hp| hp.child_rule("Pattern"))
        else {
            return tail_fn(self, &env_after, &scope_after);
        };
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
                        },
                    );
                    prim(PrimOp::RefNew, vec![rhs.expr])
                } else {
                    env_after.insert(
                        raw,
                        Binding::Val {
                            var: vn.clone(),
                            is_float: rhs.is_float,
                            is_array: rhs.is_array,
                        },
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
                Ok(TypedExpr {
                    expr: let_in(vn, val_e, tail.expr),
                    is_float: tail.is_float,
                    is_array: tail.is_array,
                })
            }
            Pat::Wild => {
                let vn = self.fresh.fresh("_w");
                let tail = self.lower_let_vals(
                    rest_vals,
                    eval_env,
                    eval_scope,
                    env_after,
                    scope_after,
                    tail_fn,
                )?;
                Ok(TypedExpr {
                    expr: let_in(vn, rhs.expr, tail.expr),
                    is_float: tail.is_float,
                    is_array: tail.is_array,
                })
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
                let tail_meta = Rc::new(Cell::new((false, false)));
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
                            env_after.insert(
                                k.clone(),
                                Binding::Val {
                                    var: v.clone(),
                                    is_float: false,
                                    is_array: false,
                                },
                            );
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
                                tail_meta_cb.set((t.is_float, t.is_array));
                                t.expr
                            }
                            Err(e) => {
                                sub.record_error(e);
                                unit()
                            }
                        }
                    }),
                );
                let empty = BTreeMap::new();
                let compiled = compile_pat_arms(&sv, vec![arm], &empty, &s2, &mut self.fresh);
                self.take_error()?;
                let (is_float, is_array) = tail_meta.get();
                Ok(TypedExpr {
                    expr: let_in(sv, rhs.expr, compiled),
                    is_float,
                    is_array,
                })
            }
        }
    }

    fn lower_typed_expr(
        &mut self,
        te: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ae) = te.child_rule("AssignExpr") {
            return self.lower_assign_expr(ae, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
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
            return self.lower_assign_target(lhs_te, rhs, env, scope);
        }
        self.lower_tuple_expr(lhs_te, env, scope)
    }

    fn lower_assign_target(
        &mut self,
        lhs_te: &CstNode,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // Check for variable assignment (`c <- c + 1`) vs array index assignment (`arr.[i] <- v`)
        let atomics = lhs_te.find_all("Atomic");
        if atomics.len() == 1 {
            let at = atomics[0];
            let pfs = at.child_rules("PostFix");
            if pfs.is_empty()
                && let Some(ac) = at.child_rule("AtomCore")
                && let Some(tok) = find_first_token_kind(ac, "IdentText")
                && let Some(Binding::MutCell { cell, .. }) = env.get(&tok.text)
            {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![var(cell), rhs.expr],
                )));
            }
            if pfs.len() == 1
                && (pfs[0].has_token(".[") || pfs[0].has_token("["))
                && let Some(ia) = pfs[0].child_rule("IndexArgs")
                && let Some(ie) = ia.child_rule("IndexElem")
                && let Some(re) = ie.child_rule("RangeExpr")
            {
                let arr_e =
                    self.lower_atom_core(at.child_rule("AtomCore").unwrap(), None, env, scope)?;
                let idx_e = self.lower_range_expr(re, env, scope)?;
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArraySet,
                    vec![arr_e.expr, idx_e.expr, rhs.expr],
                )));
            }
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_tuple_expr(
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
        let items = node.child_rules("OrExpr");
        if let Some(first) = items.first() {
            return self.lower_or_expr(first, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_or_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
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
        let items = node.child_rules("CompareExpr");
        let mut cur = self.lower_compare_expr(items[0], env, scope)?;
        for rhs in items.into_iter().skip(1) {
            let r = self.lower_compare_expr(rhs, env, scope)?;
            cur = TypedExpr::scalar(if_else(cur.expr, r.expr, bool_lit(false)));
        }
        Ok(cur)
    }

    fn lower_compare_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("HatExpr");
        let ops = node.child_rules("CompareOp");
        let first = self.lower_hat_expr(items[0], env, scope)?;
        if ops.is_empty() {
            return Ok(first);
        }
        let mut pairs = Vec::with_capacity(ops.len());
        for (op_n, rhs_n) in ops.into_iter().zip(items.into_iter().skip(1)) {
            let r = self.lower_hat_expr(rhs_n, env, scope)?;
            pairs.push((op_n.collect_text().trim().to_owned(), r));
        }
        let mut pos = 0;
        let res = fold_infix(
            first,
            &pairs,
            1,
            &mut pos,
            &|op| match op {
                "|>" => (1, false),
                "<|" => (1, true),
                ">>" | "<<" => (2, false),
                "||" | "or" => (3, false),
                "&&" | "&" => (4, false),
                _ => (5, false),
            },
            &mut |l, op, r| self.combine_fs_compare(l, op, r),
        );
        Ok(res)
    }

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
            "||" | "or" => TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr)),
            "&&" | "&" => TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false))),
            _ => {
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
                    ("=", false) => PrimOp::Eq,
                    ("<>", false) | ("!=", false) => PrimOp::Ne,
                    ("<", false) => PrimOp::Lt,
                    ("<=", false) => PrimOp::Le,
                    (">", false) => PrimOp::Gt,
                    (">=", false) => PrimOp::Ge,
                    _ => PrimOp::Eq,
                };
                TypedExpr::scalar(prim(prim_op, vec![le, re]))
            }
        }
    }

    fn lower_hat_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cons = node
            .child_rule("ConsExpr")
            .ok_or("HatExpr missing ConsExpr")?;
        self.lower_cons_expr(cons, env, scope)
    }

    fn lower_cons_expr(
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
        self.lower_add_expr(ae, env, scope)
    }

    fn lower_add_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("MulExpr");
        let ops = node.child_rules("AddOp");
        let mut cur = self.lower_mul_expr(items[0], env, scope)?;
        for (op_n, rhs_n) in ops.into_iter().zip(items.into_iter().skip(1)) {
            let r = self.lower_mul_expr(rhs_n, env, scope)?;
            let op_txt = op_n.collect_text();
            let op = op_txt.trim();
            let is_f = cur.is_float || r.is_float;
            let le = promote_if_needed(cur.expr, cur.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let prim_op = match (op, is_f) {
                ("+", true) => PrimOp::FAdd,
                ("-", true) => PrimOp::FSub,
                ("+", false) => PrimOp::Add,
                ("-", false) => PrimOp::Sub,
                _ => PrimOp::Add,
            };
            cur = TypedExpr {
                expr: prim(prim_op, vec![le, re]),
                is_float: is_f,
                is_array: false,
            };
        }
        Ok(cur)
    }

    fn lower_mul_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("PowExpr");
        let ops = node.child_rules("MulOp");
        let mut cur = self.lower_pow_expr(items[0], env, scope)?;
        for (op_n, rhs_n) in ops.into_iter().zip(items.into_iter().skip(1)) {
            let r = self.lower_pow_expr(rhs_n, env, scope)?;
            let op_txt = op_n.collect_text();
            let op = op_txt.trim();
            let is_f = cur.is_float || r.is_float;
            let le = promote_if_needed(cur.expr, cur.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let prim_op = match (op, is_f) {
                ("*", true) => PrimOp::FMul,
                ("/", true) => PrimOp::FDiv,
                ("*", false) => PrimOp::Mul,
                ("/", false) => PrimOp::Div,
                ("%", false) => PrimOp::Mod,
                _ => PrimOp::Mul,
            };
            cur = TypedExpr {
                expr: prim(prim_op, vec![le, re]),
                is_float: is_f,
                is_array: false,
            };
        }
        Ok(cur)
    }

    fn lower_pow_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let pe = node
            .child_rule("PrefixExpr")
            .ok_or("PowExpr missing PrefixExpr")?;
        self.lower_prefix_expr(pe, env, scope)
    }

    fn lower_prefix_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(po) = node.child_rule("PrefixOp")
            && let Some(inner) = node.child_rule("PrefixExpr")
        {
            let rhs = self.lower_prefix_expr(inner, env, scope)?;
            let op_txt = po.collect_text();
            let op = op_txt.trim();
            if op == "-" {
                return Ok(if rhs.is_float {
                    TypedExpr::float(prim(PrimOp::FNeg, vec![rhs.expr]))
                } else {
                    TypedExpr::scalar(prim(PrimOp::Neg, vec![rhs.expr]))
                });
            }
            if op == "not" || op == "!" {
                return Ok(TypedExpr::scalar(if_else(
                    rhs.expr,
                    bool_lit(false),
                    bool_lit(true),
                )));
            }
            return Ok(rhs);
        }
        if let Some(ke) = node.child_rule("KeywordExpr") {
            return self.lower_keyword_expr(ke, env, scope);
        }
        if let Some(ae) = node.child_rule("AppExpr") {
            return self.lower_app_expr(ae, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_keyword_expr(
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
                };
            }
            return Ok(TypedExpr {
                expr: if_else(cond, then_t.expr, else_t.expr),
                is_float: then_t.is_float || else_t.is_float,
                is_array: then_t.is_array || else_t.is_array,
            });
        }

        if let Some(me) = ke.child_rule("MatchExpr") {
            let scrut = self
                .lower_block_at(me.child_rule("BlockAt").unwrap(), env, scope)?
                .expr;
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let cs = me.child_rule("Clauses").unwrap();
            let body = self.lower_clauses(&sv, cs, env, &s2)?;
            return Ok(TypedExpr::scalar(let_in(sv, scrut, body)));
        }

        if let Some(te) = ke.child_rule("TryExpr") {
            let bas = te.child_rules("BlockAt");
            let try_t = self.lower_block_at(bas[0], env, scope)?;
            if let Some(cs) = te.child_rule("Clauses") {
                let ex_v = self.fresh.fresh("_ex");
                let mut s2 = scope.clone();
                s2.insert(ex_v.clone());
                let handler_e = self.lower_clauses(&ex_v, cs, env, &s2)?;
                return Ok(TypedExpr {
                    expr: try_catch(try_t.expr, ex_v, handler_e),
                    is_float: try_t.is_float,
                    is_array: try_t.is_array,
                });
            }
            return Ok(try_t);
        }

        if ke.has_token("while") {
            let bas = ke.child_rules("BlockAt");
            let cond = self.lower_block_at(bas[0], env, scope)?.expr;
            let body = self.lower_block_at(bas[1], env, scope)?.expr;
            return Ok(TypedExpr::scalar(while_loop(cond, body)));
        }

        if let Some(fe) = ke.child_rule("ForExpr") {
            let var_name = fe
                .child_rule("Pattern")
                .and_then(|p| find_first_token_kind(p, "IdentText"))
                .map(|t| t.text.clone())
                .unwrap_or_else(|| "_i".to_owned());
            let tes = fe.child_rules("TypedExpr");
            let lo = self.lower_typed_expr(tes[0], env, scope)?.expr;
            let hi = self.lower_typed_expr(tes[1], env, scope)?.expr;
            let down = fe.has_token("downto");

            let cell_v = self.fresh.fresh(&format!("_{}_cell", clean_sym(&var_name)));
            let hi_v = self.fresh.fresh("_hi");
            let iter_v = self.fresh.fresh(&format!("_{}", clean_sym(&var_name)));
            let mut env2 = env.clone();
            env2.insert(
                var_name,
                Binding::Val {
                    var: iter_v.clone(),
                    is_float: false,
                    is_array: false,
                },
            );
            let mut scope2 = scope.clone();
            scope2.insert(cell_v.clone());
            scope2.insert(hi_v.clone());
            scope2.insert(iter_v.clone());

            let fb = fe.child_rule("ForBody").unwrap();
            let body_e = self
                .lower_block_at(fb.child_rule("BlockAt").unwrap(), &env2, &scope2)?
                .expr;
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
            for ap in ke.child_rules("AtomicPattern") {
                let p = self.lower_atomic_pattern(ap)?;
                let raw = match p {
                    Pat::Var(v) => v,
                    _ => "_".to_owned(),
                };
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                env2.insert(
                    raw,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: false,
                        is_array: false,
                    },
                );
                scope2.insert(pv.clone());
                pvars.push(pv);
            }
            let body_e = self.lower_block_at(ba, &env2, &scope2)?.expr;
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body_e, scope)));
        }

        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_app_expr(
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

        let mut args = Vec::with_capacity(arg_nodes.len());
        for an in arg_nodes {
            args.push(self.lower_arg_expr(an, env, scope)?);
        }

        if let Some(at) = ah.child_rule("Atomic") {
            let head_path = atomic_simple_path(at);
            if let Some(path) = head_path {
                return self.lower_fsharp_call(at, &path, args, env);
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
        env: &BTreeMap<String, Binding>,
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
                });
            }
            if let Some(b @ (Binding::Val { .. } | Binding::MutCell { .. })) = env.get(raw) {
                let callee = self.eval_binding(b);
                return Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                    callee.expr,
                    args.into_iter().map(|a| a.expr).collect(),
                )));
            }
        }
        if let Some(r) = self.resolve_name(path) {
            return Ok(self.apply_resolved(r, args));
        }
        if is_builtin_call(path, args.len()) {
            return Ok(self.lower_builtin_call(path, args));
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
                    expr: app(sym, args.into_iter().map(|a| a.expr).collect()),
                    is_float: ret_float,
                    is_array: false,
                }
            }
        }
    }

    /// The builtin functions and constructors that `is_builtin_call` accepts.
    fn lower_builtin_call(&mut self, path: &[String], args: Vec<TypedExpr>) -> TypedExpr {
        let joined = path.join(".");
        if joined == "printfn" {
            // printfn "%d" val / printfn "%s" val / printfn "text"
            let arg_e = if args.len() >= 2 {
                if let FrontendExpr::StrLit(ref fmt) = args[0].expr
                    && fmt.contains("%s")
                {
                    args[1].expr.clone()
                } else {
                    prim(PrimOp::IntToStr, vec![args[1].expr.clone()])
                }
            } else if args.len() == 1 {
                args[0].expr.clone()
            } else {
                str_lit("")
            };
            return TypedExpr::scalar(rt_println(arg_e, &mut self.fresh));
        }
        if joined == "Array.zeroCreate" {
            let n = args
                .into_iter()
                .next()
                .map(|a| a.expr)
                .unwrap_or_else(|| int(0));
            return TypedExpr::array(prim(PrimOp::ArrayNew, vec![n, int(0)]));
        }
        if joined == "Array.length" && args.len() == 1 {
            return TypedExpr::scalar(prim(
                PrimOp::ArrayLen,
                vec![args.into_iter().next().unwrap().expr],
            ));
        }
        if joined == "int" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            return TypedExpr::scalar(if a.is_float {
                prim(PrimOp::FloatToInt, vec![a.expr])
            } else {
                a.expr
            });
        }
        if joined == "float" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            return TypedExpr::float(if a.is_float {
                a.expr
            } else {
                prim(PrimOp::IntToFloat, vec![a.expr])
            });
        }
        if joined == "abs" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            if a.is_float {
                return TypedExpr::float(prim(PrimOp::FAbs, vec![a.expr]));
            }
            let av = self.fresh.fresh("_abs");
            return TypedExpr::scalar(let_in(
                &av,
                a.expr,
                if_else(
                    prim(PrimOp::Lt, vec![var(&av), int(0)]),
                    prim(PrimOp::Neg, vec![var(&av)]),
                    var(&av),
                ),
            ));
        }
        if joined == "round" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            let rv = self.fresh.fresh("_rnd");
            return TypedExpr::scalar(let_in(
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
            ));
        }
        if joined == "fst" && args.len() == 1 {
            return self.extract_tuple_elem(args.into_iter().next().unwrap().expr, 0);
        }
        if joined == "snd" && args.len() == 1 {
            return self.extract_tuple_elem(args.into_iter().next().unwrap().expr, 1);
        }
        if joined == "failwith" || joined == "raise" {
            let a = args
                .into_iter()
                .next()
                .map(|x| x.expr)
                .unwrap_or_else(|| int(1));
            return TypedExpr::scalar(throw_expr(a));
        }
        if joined == "Some" && args.len() == 1 {
            return TypedExpr::scalar(make_con(
                TAG_SOME,
                "Some",
                args.into_iter().map(|a| a.expr).collect(),
            ));
        }
        TypedExpr::scalar(unit())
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

    fn lower_arg_expr(
        &mut self,
        an: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let inner = self.lower_atomic(an.child_rule("Atomic").unwrap(), env, scope)?;
        if let Some(apo) = an.child_rule("AdjacentPrefixOp")
            && apo.collect_text().trim() == "-"
        {
            return Ok(if inner.is_float {
                TypedExpr::float(prim(PrimOp::FNeg, vec![inner.expr]))
            } else {
                TypedExpr::scalar(prim(PrimOp::Neg, vec![inner.expr]))
            });
        }
        Ok(inner)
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
        Ok(TypedExpr::scalar(unit()))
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
            return self.lower_atom_core(ac, None, env, scope);
        }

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
                } else {
                    Vec::new()
                };
                let mut res = self.lower_fsharp_call(ac, &parts, arg_t, env)?;
                for pf in &rest[1..] {
                    res = self.apply_postfix(res, pf, env, scope)?;
                }
                return Ok(res);
            }
            if rest.is_empty() && parts.len() >= 2 {
                if let Some(r) = self.resolve_name(&parts) {
                    return Ok(self.resolved_value(r));
                }
                // `xs.Length` on a module-level value: lowered as a postfix below.
                if self.resolve_name(&parts[..1]).is_none() {
                    return Err(unresolved_at(ac, &parts.join(".")));
                }
            }
        }

        let mut cur = self.lower_atom_core(ac, None, env, scope)?;
        for pf in pfs {
            cur = self.apply_postfix(cur, pf, env, scope)?;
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
        if (pf.has_token(".[") || pf.has_token("["))
            && let Some(ia) = pf.child_rule("IndexArgs")
            && let Some(ie) = ia.child_rule("IndexElem")
            && let Some(re) = ie.child_rule("RangeExpr")
        {
            let idx = self.lower_range_expr(re, env, scope)?;
            return Ok(TypedExpr::scalar(prim(
                if recv.is_array {
                    PrimOp::ArrayGet
                } else {
                    PrimOp::StrByteAt
                },
                vec![recv.expr, idx.expr],
            )));
        }
        if let Some(dt) = pf.child_rule("DotTarget") {
            let prop = dot_target_name(dt);
            if prop == "Length" {
                return Ok(TypedExpr::scalar(if recv.is_array {
                    prim(PrimOp::ArrayLen, vec![recv.expr])
                } else {
                    prim(PrimOp::StrLen, vec![recv.expr])
                }));
            }
            if let Some(cands) = self.field_accessors.get(&prop) {
                let mut alts = Vec::with_capacity(cands.len());
                for (cname, tag, arity, idx) in cands {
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
        Ok(recv)
    }

    fn lower_atom_core(
        &mut self,
        ac: &CstNode,
        _extra: Option<&CstNode>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if ac.collect_text().trim() == "[]" {
            return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
        }
        if let Some(pb) = ac.child_rule("ParenBody") {
            if let Some(ba) = pb.child_rule("BlockAt") {
                return self.lower_block_at(ba, env, scope);
            }
            return Ok(TypedExpr::scalar(unit()));
        }
        if ac.has_token("(") && ac.child_rule("ParenBody").is_none() {
            return Ok(TypedExpr::scalar(unit()));
        }
        if let Some(bb) = ac.child_rule("BraceBody")
            && let Some(rfs) = bb.child_rule("RecordExprFieldsAt")
        {
            let mut field_vals = BTreeMap::new();
            for rf in rfs.child_rules("RecordExprField") {
                if let Some(li) = rf.child_rule("LongIdent")
                    && let Some(va) = rf.child_rule("ValueAt")
                {
                    let fnm = li.collect_text().trim().to_owned();
                    let items = va.child_rules("SeqItem");
                    let val = self.lower_seq_items(&items, env, scope)?;
                    field_vals.insert(fnm, val.expr);
                }
            }
            for rec in &self.records {
                if rec.fields.len() == field_vals.len()
                    && rec.fields.iter().all(|f| field_vals.contains_key(f))
                {
                    let args: Vec<FrontendExpr> = rec
                        .fields
                        .iter()
                        .map(|f| field_vals.get(f).cloned().unwrap_or_else(unit))
                        .collect();
                    return Ok(TypedExpr::scalar(make_con(rec.tag, rec.ctor.clone(), args)));
                }
            }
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
                _ => TypedExpr::scalar(unit()),
            });
        }
        if let Some(tok) = find_first_token_kind(ac, "IdentText") {
            let id = &tok.text;
            if let Some(b) = env.get(id) {
                return Ok(self.eval_binding(b));
            }
            // ADR 0052: this module, opened modules, then the builtin `None`.
            if let Some(r) = self.resolve_name(std::slice::from_ref(id)) {
                return Ok(self.resolved_value(r));
            }
            if id == "None" {
                return Ok(TypedExpr::scalar(make_con(TAG_NONE, "None", Vec::new())));
            }
            return Err(unresolved_at(ac, id));
        }
        Ok(TypedExpr::scalar(unit()))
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
            } => TypedExpr {
                expr: var(v),
                is_float: *is_float,
                is_array: *is_array,
            },
            Binding::MutCell {
                cell,
                is_float,
                is_array,
            } => TypedExpr {
                expr: prim(PrimOp::RefGet, vec![var(cell)]),
                is_float: *is_float,
                is_array: *is_array,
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
                    }
                }
            }
        }
    }

    /// The clauses of a `match` or `try ... with` over the value in `sv`. The clauses of an
    /// active pattern match the value that its function returns for `sv`; a clause that
    /// fails falls to the clauses after it (ADR 0063).
    fn lower_clauses(
        &mut self,
        sv: &str,
        cs: &CstNode,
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
        let empty = BTreeMap::new();
        let mut rest: Option<FrontendExpr> = None;
        for g in groups.into_iter().rev() {
            let target = match g.active {
                Some(_) => self.fresh.fresh("_ap"),
                None => sv.to_owned(),
            };
            let mut s2 = scope.clone();
            s2.insert(target.clone());
            let mut arms: Vec<PatArm<'static>> = g
                .clauses
                .into_iter()
                .map(|(pat, cl)| self.clause_arm(pat, cl, env))
                .collect();
            if let Some(r) = rest.take() {
                arms.push((Pat::Wild, None, Box::new(move |_, _, _| r)));
            }
            let out = compile_pat_arms(&target, arms, &empty, &s2, &mut self.fresh);
            rest = Some(match g.active {
                Some((fn_sym, mut args)) => {
                    args.push(var(sv));
                    let_in(target, app(fn_sym, args), out)
                }
                None => out,
            });
        }
        self.take_error()?;
        Ok(rest.unwrap_or_else(|| int(0)))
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
                env2.insert(
                    k.clone(),
                    Binding::Val {
                        var: v.clone(),
                        is_float: false,
                        is_array: false,
                    },
                );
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
            return Ok(lower_const_text(&sc.collect_text())?.expr);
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
        let ors = pn.child_rules("PatternOr");
        let p = self.lower_pattern_or(ors[0])?;
        if ors.len() > 1 {
            let outer_as = ors[1].collect_text().trim().to_owned();
            if !outer_as.is_empty() && outer_as != "_" {
                return Ok(Pat::As(outer_as, Box::new(p)));
            }
        }
        Ok(p)
    }

    fn lower_pattern_or(&mut self, po: &CstNode) -> Result<Pat, String> {
        let ands = po.child_rules("PatternAnd");
        let mut iter = ands.into_iter().map(|a| self.lower_pattern_and(a));
        let first = iter.next().transpose()?.unwrap_or(Pat::Wild);
        iter.try_fold(first, |acc, n| Ok(Pat::Or(Box::new(acc), Box::new(n?))))
    }

    fn lower_pattern_and(&mut self, pa: &CstNode) -> Result<Pat, String> {
        let tups = pa.child_rules("PatternTuple");
        self.lower_pattern_tuple(tups[0])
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
        if let Some(ap) = pa.child_rule("AtomicPattern") {
            return self.lower_atomic_pattern(ap);
        }
        Ok(Pat::Wild)
    }

    fn lower_atomic_pattern(&mut self, ap: &CstNode) -> Result<Pat, String> {
        if ap.collect_text().trim() == "[]" {
            return Ok(Pat::Con {
                ctor: "Nil".to_owned(),
                tag: TAG_NIL,
                args: Vec::new(),
            });
        }
        if let Some(p) = ap.child_rule("Pattern") {
            return self.lower_pattern(p);
        }
        if let Some(sc) = ap.child_rule("SConst") {
            let te = lower_const_text(&sc.collect_text())?;
            return Ok(match &te.expr {
                FrontendExpr::IntLit(n) => Pat::Int(*n),
                FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
                _ => Pat::Wild,
            });
        }
        if let Some(li) = ap.child_rule("LongIdent") {
            let txt = li.collect_text().trim().to_owned();
            let path: Vec<String> = txt.split('.').map(|p| p.trim().to_owned()).collect();
            if self.active_cases.contains_key(&txt) {
                return Err(unsupported_active_pattern(li, &txt));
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
        Ok(Pat::Wild)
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

/// The builtins that a call `path` with `argc` arguments lowers to (looked up after the
/// names of the modules, ADR 0052).
fn is_builtin_call(path: &[String], argc: usize) -> bool {
    match path.join(".").as_str() {
        "printfn" | "Array.zeroCreate" | "failwith" | "raise" => true,
        "Array.length" | "int" | "float" | "abs" | "round" | "fst" | "snd" | "Some" => argc == 1,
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
        let decoded = unescape_string(inner);
        return Ok(TypedExpr::scalar(int(decoded
            .chars()
            .next()
            .map(|ch| ch as i64)
            .unwrap_or(0))));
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
            unescape_string(inner)
        } else {
            s.to_owned()
        };
        return Ok(TypedExpr::scalar(str_lit(decoded)));
    }
    lower_const_text(&c.collect_text())
}

fn lower_const_text(raw: &str) -> Result<TypedExpr, String> {
    let t = raw.trim();
    if t == "true" {
        return Ok(TypedExpr::scalar(bool_lit(true)));
    }
    if t == "false" {
        return Ok(TypedExpr::scalar(bool_lit(false)));
    }
    if t == "null" {
        return Ok(TypedExpr::scalar(int(0)));
    }
    let neg = t.starts_with('-');
    let body = t.strip_prefix('-').unwrap_or(t);
    let clean: String = body
        .chars()
        .filter(|c| {
            *c != '_' && !c.is_ascii_alphabetic()
                || *c == 'e'
                || *c == 'E'
                || *c == 'x'
                || *c == 'X'
                || *c == 'b'
                || *c == 'B'
                || *c == 'o'
                || *c == 'O'
        })
        .collect();
    if body.contains('.')
        || ((body.contains('e') || body.contains('E'))
            && !body.starts_with("0x")
            && !body.starts_with("0X"))
    {
        let flt_clean: String = body
            .chars()
            .filter(|c| *c != '_' && !matches!(c, 'f' | 'F' | 'd' | 'D' | 'm' | 'M'))
            .collect();
        let v: f64 = flt_clean
            .parse()
            .map_err(|e| format!("bad F# float '{t}': {e}"))?;
        return Ok(TypedExpr::float(float_lit(if neg { -v } else { v })));
    }
    let int_clean: String = clean
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .to_owned();
    let v = if let Some(h) = int_clean
        .strip_prefix("0x")
        .or_else(|| int_clean.strip_prefix("0X"))
    {
        i64::from_str_radix(h, 16).map_err(|e| format!("bad F# hex '{t}': {e}"))?
    } else if let Some(o) = int_clean
        .strip_prefix("0o")
        .or_else(|| int_clean.strip_prefix("0O"))
    {
        i64::from_str_radix(o, 8).map_err(|e| format!("bad F# oct '{t}': {e}"))?
    } else if let Some(b) = int_clean
        .strip_prefix("0b")
        .or_else(|| int_clean.strip_prefix("0B"))
    {
        i64::from_str_radix(b, 2).map_err(|e| format!("bad F# bin '{t}': {e}"))?
    } else {
        int_clean
            .parse::<i64>()
            .map_err(|e| format!("bad F# int '{t}': {e}"))?
    };
    Ok(TypedExpr::scalar(int(if neg { -v } else { v })))
}

fn find_first_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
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

fn is_fn_binding(b: &CstNode) -> bool {
    b.child_rule("HeadPattern")
        .and_then(|hp| hp.find_first("PatternApp"))
        .and_then(|pa| pa.child_rule("PatternHead"))
        .is_some()
}

/// A type whose members have bodies (methods, properties, constructors, `let`/`do`)
/// is unsupported; abstract members, `val` fields, and attributed member signatures are
/// signatures (ADR 0051).
fn ensure_no_member_bodies(tds: &CstNode) -> Result<(), String> {
    let has_body = |md: &&CstNode| {
        let Some(mc) = md.child_rule("MemberCore") else {
            return false;
        };
        mc.child_rule("AutoProperty").is_some()
            || mc.child_rule("LetAt").is_some()
            || mc.child_rule("Block").is_some()
            || mc.child_rule("BlockAt").is_some()
            || mc
                .child_rule("MemberBinding")
                .is_some_and(|mb| mb.child_rule("Block").is_some() || mb.child_rule("Accessor").is_some())
            || mc
                .child_rule("CtorBody")
                .is_some_and(|cb| cb.child_rule("Block").is_some())
    };
    match tds
        .find_all("TypeDefn")
        .into_iter()
        .find(|td| td.find_all("MemberDefn").iter().any(has_body))
    {
        Some(td) => Err(unsupported_declaration(td)),
        None => Ok(()),
    }
}

#[allow(clippy::type_complexity)]
fn parse_binding_head(b: &CstNode) -> Option<(String, Vec<(String, bool, bool)>, bool, bool)> {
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
            None => ph.collect_text().trim().to_owned(),
        };
        let mut params = Vec::new();
        for ap in p_app.child_rules("AtomicPattern") {
            let txt = ap.collect_text();
            let tr = txt.trim();
            if tr == "()" {
                params.push(("_unit".to_owned(), false, false));
            } else if tr == "_" {
                params.push(("_".to_owned(), false, false));
            } else if let Some(inner_pt) = ap.find_first("PatternTyped") {
                let pname = inner_pt
                    .child_rule("PatternCons")
                    .map(|pc| pc.collect_text().trim().to_owned())
                    .unwrap_or_else(|| "_".to_owned());
                let ty = inner_pt
                    .child_rule("TypeWithConstraints")
                    .map(|t| t.collect_text())
                    .unwrap_or_default();
                params.push((pname, is_float_ty(&ty), ty.contains("[]")));
            } else if let Some(tok) = find_first_token_kind(ap, "IdentText") {
                params.push((tok.text.clone(), false, false));
            } else {
                params.push(("_".to_owned(), false, false));
            }
        }
        return Some((name, params, ret_f, has_entry));
    }

    // 0-arg top-level value binding like `let x = ...`
    if let Some(ap) = p_app.child_rule("AtomicPattern")
        && let Some(tok) = find_first_token_kind(ap, "IdentText")
    {
        return Some((tok.text.clone(), Vec::new(), ret_f, has_entry));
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
fn only_child_rule<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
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
fn atomic_base_ident(ac: &CstNode) -> Option<String> {
    let tok = find_first_token_kind(ac, "IdentText")?;
    (ac.collect_text().trim() == tok.text).then(|| tok.text.clone())
}

fn atomic_simple_path(at: &CstNode) -> Option<Vec<String>> {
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

fn dot_target_name(dt: &CstNode) -> String {
    find_first_token_kind(dt, "IdentText")
        .map(|t| t.text.clone())
        .unwrap_or_else(|| dt.collect_text().trim().to_owned())
}
