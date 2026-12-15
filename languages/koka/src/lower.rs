//! CST -> `FrontendCoreModule` lowering for Koka 3 via `libpeghs` (`Koka.hpeg`).

use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, HandlerKind, PrimOp,
};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms, fold_infix};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, clean_sym, ctor_hash, float_lit, handle_expr, if_else, int,
    let_in, make_con, make_mimoid_entry, make_module, perform, prim, resume_expr, rt_println,
    simple_fn, str_lit, throw_expr, try_catch, unescape_string, unit, var, while_loop,
};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind, generated_symbol,
    qualified_symbol,
};
use mimoid_lang_common::peghs::{
    CstNode, PeghsGrammar, unknown_module, unresolved_name, unsupported_declaration,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

use crate::typeck::{self, Arg, ImplicitVal, Plan};
use mimoid_lang_common::types::Ty;

const KOKA_GRAMMAR: &str = include_str!("../grammar/Koka.hpeg");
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

/// The functions the lowering matches by name (ADR 0052 resolution step 5).
const BUILTIN_FNS: &[&str] = &[
    "println",
    "print",
    "show",
    "sqrt",
    "abs",
    "floor",
    "ceiling",
    "ceil",
    "float64",
    "vector",
    "int",
    "round",
    "throw",
    "throw-exn",
    "resume",
];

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

/// Koka's standard library is every module under `std/`. An `import` of such a module that no
/// input defines is skipped until a later ADR adds the standard library (ADR 0052).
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
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, KOKA_TRIVIA)?.cst)
}

/// The full module name (ADR 0052): the `module` header (`std/core/list` is
/// `std.core.list`), or the file stem when the file has no header.
fn module_path(path: &Path, root: &CstNode) -> ModulePath {
    root.child_rule("ModuleHead")
        .and_then(|mh| mh.child_rule("ModulePathTok"))
        .map(|mp| ModulePath::from_dotted(mp.collect_text().trim()))
        .unwrap_or_else(|| {
            ModulePath::from_dotted(
                &path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        })
}

/// `pub` and `public` export a declaration; no visibility and `private` do not.
fn is_pub(decl: &CstNode) -> bool {
    decl.child_rule("Visibility")
        .is_some_and(|v| v.collect_text().trim() != "private")
}

pub(crate) fn top_decls(root: &CstNode) -> Vec<&CstNode> {
    root.child_rule("ProgramBody")
        .map(|pb| pb.find_all("TopDecl"))
        .unwrap_or_default()
}

/// The names one file defines in `module`. Functions and constructors are qualified by the
/// module path; effect operations are recorded as `NameKind::Value` whose symbol is the
/// qualified operation label used by `perform` and the handlers.
fn declared_names(root: &CstNode, module: &ModulePath) -> Vec<ExportedName> {
    let mut out = Vec::new();
    for td in top_decls(root) {
        if let Some(tyd) = td.child_rule("TypeDecl") {
            let type_pub = tyd.child_rule("DataTypeDecl").is_some_and(is_pub);
            for con in tyd.find_all("Constructor") {
                if let Some(tok) = find_token_kind(con, "ConTok") {
                    let symbol = qualified_symbol(module, &tok.text);
                    out.push(ExportedName {
                        name: tok.text.clone(),
                        kind: NameKind::Constructor {
                            tag: ctor_hash(&symbol),
                            arity: ctor_arity(con),
                        },
                        symbol,
                        public: type_pub
                            && con
                                .child_rule("Visibility")
                                .is_none_or(|v| v.collect_text().trim() != "private"),
                    });
                }
            }
        } else if let Some(ed) = td.child_rule("EffectDecl") {
            let public = is_pub(ed);
            for od in ed.find_all("OpDecl") {
                if let Some(id) = od.child_rule("Identifier") {
                    let name = id.collect_text().trim().to_owned();
                    out.push(ExportedName {
                        symbol: qualified_symbol(module, &name),
                        name,
                        kind: NameKind::Value,
                        public,
                    });
                }
            }
        } else if let Some(pd) = td.child_rule("PureDecl")
            && let Some(fd) = pd.child_rule("FunDecl")
            && let Some(qi) = fd.child_rule("QIdentifier")
        {
            let name = qi.collect_text().trim().to_owned();
            let arity = fd
                .child_rule("FunDef")
                .and_then(|d| d.child_rule("Parameters"))
                .map(|p| extract_koka_params(p).len())
                .unwrap_or(0);
            out.push(ExportedName {
                symbol: qualified_symbol(module, &name),
                name,
                kind: NameKind::Function { arity },
                public: is_pub(pd),
            });
        }
    }
    out
}

fn ctor_arity(con: &CstNode) -> usize {
    con.child_rule("ConPars")
        .map(|cp| cp.find_all("ConBinder").len())
        .unwrap_or(0)
}

pub fn collect_interface(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
) -> Result<ModuleInterface, String> {
    let module = module_path(path, cst);
    let mut names = declared_names(cst, &module);
    names.extend(typeck::type_names(cst, &module));
    Ok(ModuleInterface {
        input_index,
        modules: vec![ModuleEntry::new(module, names)],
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
    pub(crate) env: NameEnv,
    pub(crate) imports: Vec<Import>,
}

fn read_imports(root: &CstNode, env: &NameEnv) -> Result<Vec<Import>, String> {
    let mut out = Vec::new();
    for idecl in root.find_all("ImportDecl") {
        let toks = idecl.child_rules("ModulePathTok");
        let Some(first) = toks.first() else {
            continue;
        };
        let alias_text = first.collect_text().trim().to_owned();
        let module_text = if let Some(second) = toks.get(1) {
            second.collect_text().trim().to_owned()
        } else if let Some(mp) = idecl
            .child_rule("ImportCondBraces")
            .and_then(|b| b.find_first("ImportCond"))
            .and_then(|c| c.child_rule("ModulePathTok"))
        {
            mp.collect_text().trim().to_owned()
        } else {
            alias_text.clone()
        };
        let module = ModulePath::from_dotted(&module_text);
        let skipped = !env.has_module(&module);
        if skipped && !is_stdlib_module(&module) {
            return Err(unknown_module(idecl, &module_text));
        }
        out.push(Import {
            alias: ModulePath::from_dotted(&alias_text),
            module,
            skipped,
        });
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
    let imports = read_imports(cst, env)?;
    let fresh = Fresh::with_prefix(generated_symbol(&module, input_index, ""));
    let scope = Rc::new(Scope {
        module,
        env: env.clone(),
        imports,
    });
    let checked = typeck::check(cst, &scope, false)?;
    let mut ctx = LowerCtx::new(scope, fresh, Rc::new(checked.plans));
    ctx.lower_program(cst, is_entry)?;
    Ok(make_module("koka", ctx.ctors, ctx.funcs))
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
    },
}

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_float: bool,
    is_array: bool,
    is_str: bool,
    elem_float: bool,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: false,
            elem_float: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_array: false,
            is_str: false,
            elem_float: false,
        }
    }

    fn array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
            is_str: false,
            elem_float: false,
        }
    }

    fn float_array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
            is_str: false,
            elem_float: true,
        }
    }

    fn text(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: true,
            elem_float: false,
        }
    }
}

/// What a name refers to (ADR 0052 resolution order).
#[derive(Debug, Clone)]
enum Resolved {
    Local(Binding),
    Func {
        sym: String,
        ret_float: bool,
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
            ret_float: false,
        }),
        NameKind::Constructor { tag, arity } => Some(Resolved::Ctor {
            sym: n.symbol.clone(),
            tag,
            arity,
        }),
        NameKind::Value => Some(Resolved::EffectOp(n.symbol.clone())),
        NameKind::Module => None,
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
    mod_fns: BTreeMap<String, (String, bool)>,
    float_elem_vars: BTreeSet<String>,
    scope: Rc<Scope>,
    plans: Rc<BTreeMap<typeck::Key, Plan>>,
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
            float_elem_vars: self.float_elem_vars,
            scope: self.scope,
            plans: self.plans,
            entry_target: None,
        }
    }
}

/// The first error raised inside a match arm closure, which must return an expression.
type ErrSlot = Rc<RefCell<Option<String>>>;

fn keep_first_error(slot: &ErrSlot, res: Result<FrontendExpr, String>) -> FrontendExpr {
    res.unwrap_or_else(|e| {
        slot.borrow_mut().get_or_insert(e);
        unit()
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
    /// `name -> (sym, ret_float)` for functions declared in this file.
    mod_fns: BTreeMap<String, (String, bool)>,
    float_elem_vars: BTreeSet<String>,
    scope: Rc<Scope>,
    /// The overloads and implicit arguments the type checker selected (ADR 0061).
    plans: Rc<BTreeMap<typeck::Key, Plan>>,
    entry_target: Option<String>,
}

impl LowerCtx {
    fn new(scope: Rc<Scope>, fresh: Fresh, plans: Rc<BTreeMap<typeck::Key, Plan>>) -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("Cons", TAG_CONS, 2);
        ctors.register_fixed("Nothing", TAG_NONE, 0);
        ctors.register_fixed("Just", TAG_SOME, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);

        Self {
            ctors,
            funcs: Vec::new(),
            fresh,
            known_ctors: BTreeMap::new(),
            effect_ops: BTreeMap::new(),
            mod_fns: BTreeMap::new(),
            float_elem_vars: BTreeSet::new(),
            scope,
            plans,
            entry_target: None,
        }
    }

    /// A context for lowering a match arm or the tail of a destructuring `val`.
    fn sub_ctx(&self) -> SubCtx {
        SubCtx {
            ctors: self.ctors.clone(),
            known_ctors: self.known_ctors.clone(),
            effect_ops: self.effect_ops.clone(),
            mod_fns: self.mod_fns.clone(),
            float_elem_vars: self.float_elem_vars.clone(),
            scope: self.scope.clone(),
            plans: self.plans.clone(),
        }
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
        let found = match split_qualified(raw) {
            None => self.resolve_unqualified(node, raw, env)?,
            Some((qual, base)) => self.resolve_qualified(node, qual, base)?,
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
        if let Some((sym, ret_float)) = self.mod_fns.get(raw) {
            return Some(Resolved::Func {
                sym: sym.clone(),
                ret_float: *ret_float,
            });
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
        if found.len() > 1 {
            let mods: BTreeSet<String> = found.into_values().map(|(_, m)| m).collect();
            return Err(ambiguous_name(node, &mods.into_iter().collect::<Vec<_>>()));
        }
        Ok(found.into_values().next().map(|(r, _)| r))
    }

    fn lower_program(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        let top_decls = top_decls(root);
        let module = self.scope.module.clone();

        // Pass 1: register ADTs, effects, and top-level function symbols.
        for td in &top_decls {
            if let Some(tyd) = td.child_rule("TypeDecl") {
                for con in tyd.find_all("Constructor") {
                    if let Some(tok) = find_token_kind(con, "ConTok") {
                        let cname = tok.text.clone();
                        let arity = ctor_arity(con);
                        let sym = qualified_symbol(&module, &cname);
                        let tag = self.ctors.get_or_register(&sym, arity);
                        self.known_ctors.insert(cname, (sym, tag, arity));
                    }
                }
            } else if let Some(ed) = td.child_rule("EffectDecl") {
                for od in ed.find_all("OpDecl") {
                    if let Some(id) = od.child_rule("Identifier") {
                        let name = id.collect_text().trim().to_owned();
                        let label = qualified_symbol(&module, &name);
                        self.effect_ops.insert(name, label);
                    }
                }
            } else if let Some(pd) = td.child_rule("PureDecl")
                && let Some(fd) = pd.child_rule("FunDecl")
                && let Some(qi) = fd.child_rule("QIdentifier")
            {
                let raw = qi.collect_text().trim().to_owned();
                let sym = qualified_symbol(&module, &raw);
                let ret_f = fd
                    .child_rule("FunDef")
                    .and_then(|d| d.child_rule("AnnotRes"))
                    .is_some_and(|ar| ar.collect_text().contains("float"));
                self.mod_fns.insert(raw, (sym, ret_f));
            }
        }

        // Pass 2: lower functions (ADR 0051).
        // Lowered: `fun`. No-code: `alias`, `type`/`struct` and `effect` (registered in pass 1).
        // Everything else (`val`, `extern`, ...) is an unsupported declaration.
        for td in &top_decls {
            let Some(decl) = td.children.iter().find(|c| !c.is_token) else {
                continue;
            };
            match decl.kind.as_str() {
                "PureDecl" => {
                    let Some(fd) = decl.child_rule("FunDecl") else {
                        let inner = decl.child_rule("ValDecl").unwrap_or(decl);
                        return Err(unsupported_declaration(inner));
                    };
                    self.lower_top_fun(fd, is_entry)?;
                }
                "AliasDecl" | "TypeDecl" | "EffectDecl" => {}
                _ => return Err(unsupported_declaration(decl)),
            }
        }

        if is_entry
            && let Some(ref target) = self.entry_target
            && !self.funcs.iter().any(|f| f.name == "mimoid_entry")
        {
            self.funcs.push(make_mimoid_entry(target));
        }
        Ok(())
    }

    fn lower_top_fun(&mut self, fd: &CstNode, is_entry: bool) -> Result<(), String> {
        let raw = fd
            .child_rule("QIdentifier")
            .map(|q| q.collect_text().trim().to_owned())
            .ok_or("FunDecl missing QIdentifier")?;
        let sym = qualified_symbol(&self.scope.module, &raw);
        let params_info = fd
            .child_rule("FunDef")
            .and_then(|d| d.child_rule("Parameters"))
            .map(extract_koka_params)
            .unwrap_or_default();

        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        let mut pvars = Vec::with_capacity(params_info.len());
        for (pname, is_flt, is_arr, implicit) in params_info {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            bind_param(
                &mut env,
                pname,
                implicit,
                Binding::Val {
                    var: pv.clone(),
                    is_float: is_flt,
                    is_array: is_arr,
                },
            );
            scope.insert(pv.clone());
            pvars.push(pv);
        }
        let body = if let Some(be) = fd.child_rule("BodyExpr")
            && let Some(ble) = be.child_rule("BlockExpr")
        {
            self.lower_block_expr(ble, &env, &scope)?.expr
        } else {
            unit()
        };
        if is_entry && raw == "main" && pvars.is_empty() {
            self.entry_target = Some(sym.clone());
        }
        self.funcs.push(simple_fn(sym, true, pvars, body));
        Ok(())
    }

    fn lower_block_expr(
        &mut self,
        ble: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(e) = ble.child_rule("Expr") {
            return self.lower_expr(e, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_block(
        &mut self,
        blk: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(sts) = blk.find_first("Statements") else {
            return Ok(TypedExpr::scalar(unit()));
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
            return Ok(TypedExpr::scalar(unit()));
        }
        let st = stmts[0];
        let rest = &stmts[1..];

        if let Some(ds) = st.child_rule("DeclStatement") {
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
                        let ret_f = fd
                            .child_rule("FunDef")
                            .and_then(|d| d.child_rule("AnnotRes"))
                            .is_some_and(|ar| ar.collect_text().contains("float"));
                        env_after.insert(
                            raw.clone(),
                            Binding::LocalFn {
                                sym: sym.clone(),
                                caps: Vec::new(),
                                ret_float: ret_f,
                            },
                        );
                        placeholders.push((raw, fd, sym, ret_f));
                    }
                }
                for (raw, fd, sym, ret_f) in placeholders {
                    let params_info = fd
                        .child_rule("FunDef")
                        .and_then(|d| d.child_rule("Parameters"))
                        .map(extract_koka_params)
                        .unwrap_or_default();
                    let mut inner_env = env_after.clone();
                    let mut inner_scope = scope.clone();
                    let mut raw_pvars = Vec::with_capacity(params_info.len());
                    for (pname, is_flt, is_arr, implicit) in params_info {
                        let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                        bind_param(
                            &mut inner_env,
                            pname,
                            implicit,
                            Binding::Val {
                                var: pv.clone(),
                                is_float: is_flt,
                                is_array: is_arr,
                            },
                        );
                        inner_scope.insert(pv.clone());
                        raw_pvars.push(pv);
                    }
                    let tmp_body = if let Some(be) = fd.child_rule("BodyExpr")
                        && let Some(ble) = be.child_rule("BlockExpr")
                    {
                        self.lower_block_expr(ble, &inner_env, &inner_scope)?.expr
                    } else {
                        unit()
                    };
                    let bound: BTreeSet<String> = raw_pvars.iter().cloned().collect();
                    let mut fvs = BTreeSet::new();
                    collect_free_vars(&tmp_body, &bound, &mut fvs);
                    let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();

                    let final_body = if caps.is_empty() {
                        tmp_body
                    } else {
                        env_after.insert(
                            raw.clone(),
                            Binding::LocalFn {
                                sym: sym.clone(),
                                caps: caps.clone(),
                                ret_float: ret_f,
                            },
                        );
                        inner_env.insert(
                            raw,
                            Binding::LocalFn {
                                sym: sym.clone(),
                                caps: caps.clone(),
                                ret_float: ret_f,
                            },
                        );
                        if let Some(be) = fd.child_rule("BodyExpr")
                            && let Some(ble) = be.child_rule("BlockExpr")
                        {
                            self.lower_block_expr(ble, &inner_env, &inner_scope)?.expr
                        } else {
                            unit()
                        }
                    };
                    let mut full_params = caps.clone();
                    full_params.extend(raw_pvars);
                    self.funcs
                        .push(simple_fn(sym, false, full_params, final_body));
                }
                return self.lower_stmt_list(rest, &env_after, scope);
            }

            if let Some(lvd) = ds.child_rule("LocalValDecl") {
                let rhs = if let Some(ble) = lvd.child_rule("BlockExpr") {
                    self.lower_block_expr(ble, env, scope)?
                } else {
                    TypedExpr::scalar(unit())
                };
                if let Some(pn) = lvd.child_rule("Pattern") {
                    let pat = self.lower_pattern(pn)?;
                    match pat {
                        Pat::Var(raw) => {
                            let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                            if rhs.elem_float {
                                self.float_elem_vars.insert(vn.clone());
                            }
                            let mut env2 = env.clone();
                            env2.insert(
                                raw,
                                Binding::Val {
                                    var: vn.clone(),
                                    is_float: rhs.is_float,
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
                                                is_float: false,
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
                            let compiled = compile_pat_arms(
                                &sv,
                                vec![(other_pat, None, Box::new(body_fn))],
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
                    TypedExpr::scalar(unit())
                };
                let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                if rhs.elem_float {
                    self.float_elem_vars.insert(vn.clone());
                }
                let mut env2 = env.clone();
                env2.insert(
                    raw,
                    Binding::MutCell {
                        cell: vn.clone(),
                        is_float: rhs.is_float,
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
                self.register_with_ops(ws);
                let body = self.lower_stmt_list(rest, env, scope)?;
                return self.wrap_with_stat(ws, body, env, scope);
            }
        }

        if let Some(es) = st.child_rule("ExprStatement") {
            let head = if let Some(ws) = es.child_rule("WithStat")
                && let Some(ble) = es.child_rule("BlockExpr")
            {
                self.register_with_ops(ws);
                let b = self.lower_block_expr(ble, env, scope)?;
                self.wrap_with_stat(ws, b, env, scope)?
            } else if let Some(be) = es.child_rule("BasicExpr") {
                self.lower_basic_expr(be, env, scope)?
            } else if let Some(re) = es.child_rule("ReturnExpr")
                && let Some(e) = re.child_rule("Expr")
            {
                self.lower_expr(e, env, scope)?
            } else {
                TypedExpr::scalar(unit())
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

        self.lower_stmt_list(rest, env, scope)
    }

    /// Give each operation a handler names the label of its declaration: an operation of
    /// this module or of an imported `pub` effect. An operation found nowhere visible (the
    /// effect of another module is not `pub`) gets a label qualified by this module, which the
    /// operation calls of this module then use. Exception handlers (`throw-exn`, `final ctl`)
    /// lower to `try`/`catch` and name no operation.
    fn register_with_ops(&mut self, ws: &CstNode) {
        for hop in ws.find_all("HandlerOp") {
            let sort_txt = hop
                .child_rule("OpSortClause")
                .map(|s| s.collect_text())
                .unwrap_or_default();
            if hop.has_token("return") || sort_txt.contains("final") {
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

    fn wrap_with_stat(
        &mut self,
        ws: &CstNode,
        body: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(handler_n) = ws
            .child_rule("WithHandler")
            .or_else(|| ws.child_rule("NamedHandler"))
            .or_else(|| ws.find_first("OpClauses"))
        else {
            return Ok(body);
        };
        let ops = handler_n.find_all("HandlerOp");
        let mut exn_handler: Option<FrontendExpr> = None;
        let mut eff_handlers = Vec::new();
        let mut ret_opt = None;

        for hop in ops {
            if hop.has_token("return") {
                if let Some(be) = hop.child_rule("BodyExpr")
                    && let Some(ble) = be.child_rule("BlockExpr")
                {
                    let raw = hop
                        .child_rule("ParamId")
                        .map(|p| p.collect_text().trim().to_owned())
                        .unwrap_or_else(|| "_r".to_owned());
                    let rv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                    let mut env2 = env.clone();
                    env2.insert(
                        raw,
                        Binding::Val {
                            var: rv.clone(),
                            is_float: false,
                            is_array: false,
                        },
                    );
                    let mut s2 = scope.clone();
                    s2.insert(rv.clone());
                    let re = self.lower_block_expr(ble, &env2, &s2)?.expr;
                    ret_opt = Some((rv, Box::new(re)));
                }
                continue;
            }
            let Some(qi) = hop.child_rule("QIdentifier") else {
                continue;
            };
            let op_name = qi.collect_text().trim().to_owned();
            let sort_txt = hop
                .child_rule("OpSortClause")
                .map(|s| s.collect_text())
                .unwrap_or_default();
            let mut env2 = env.clone();
            let mut s2 = scope.clone();
            let mut params = Vec::new();
            if let Some(op_pars) = hop.child_rule("OpParams") {
                for op in op_pars.child_rules("OpParam") {
                    let pname = op
                        .child_rule("ParamId")
                        .map(|p| p.collect_text().trim().to_owned())
                        .unwrap_or_else(|| "_p".to_owned());
                    let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                    env2.insert(
                        pname,
                        Binding::Val {
                            var: pv.clone(),
                            is_float: false,
                            is_array: false,
                        },
                    );
                    s2.insert(pv.clone());
                    params.push(pv);
                }
            }
            let raw_body = if let Some(be) = hop.child_rule("BodyExpr")
                && let Some(ble) = be.child_rule("BlockExpr")
            {
                self.lower_block_expr(ble, &env2, &s2)?.expr
            } else {
                unit()
            };

            if op_name == "throw-exn" || sort_txt.contains("final") {
                exn_handler = Some(raw_body);
            } else if sort_txt.trim() == "fun" || sort_txt.trim().is_empty() {
                eff_handlers.push(FrontendHandler {
                    op: self.op_label(&op_name),
                    params,
                    kind: HandlerKind::TailResumptive,
                    body: resume_expr(raw_body),
                });
            } else {
                // `ctl` handler: check whether body contains `Resume`
                let kind = if expr_has_resume(&raw_body) {
                    if matches!(raw_body, FrontendExpr::Resume(_)) {
                        HandlerKind::TailResumptive
                    } else {
                        HandlerKind::GeneralCont
                    }
                } else {
                    HandlerKind::Abortive
                };
                eff_handlers.push(FrontendHandler {
                    op: self.op_label(&op_name),
                    params,
                    kind,
                    body: raw_body,
                });
            }
        }

        let mut res = body.expr;
        if !eff_handlers.is_empty() {
            res = handle_expr(res, eff_handlers, ret_opt);
        }
        if let Some(eh) = exn_handler {
            let ex_v = self.fresh.fresh("_ex");
            res = try_catch(res, ex_v, eh);
        }
        Ok(TypedExpr { expr: res, ..body })
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(we) = node.child_rule("WithExpr")
            && let Some(ws) = we.child_rule("WithStat")
            && let Some(ble) = we.child_rule("BlockExpr")
        {
            self.register_with_ops(ws);
            let b = self.lower_block_expr(ble, env, scope)?;
            return self.wrap_with_stat(ws, b, env, scope);
        }
        if let Some(blk) = node.child_rule("Block") {
            return self.lower_block(blk, env, scope);
        }
        if let Some(lam) = node.child_rule("Lambda") {
            return self.lower_lambda(lam, env, scope);
        }
        if let Some(re) = node.child_rule("ReturnExpr")
            && let Some(e) = re.child_rule("Expr")
        {
            return self.lower_expr(e, env, scope);
        }
        if let Some(be) = node.child_rule("BasicExpr") {
            return self.lower_basic_expr(be, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_lambda(
        &mut self,
        lam: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let params_info = lam
            .child_rule("FunDef")
            .and_then(|d| d.child_rule("Parameters"))
            .map(extract_koka_params)
            .unwrap_or_default();
        let mut env2 = env.clone();
        let mut scope2 = scope.clone();
        let mut pvars = Vec::with_capacity(params_info.len());
        for (pname, is_flt, is_arr, implicit) in params_info {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            bind_param(
                &mut env2,
                pname,
                implicit,
                Binding::Val {
                    var: pv.clone(),
                    is_float: is_flt,
                    is_array: is_arr,
                },
            );
            scope2.insert(pv.clone());
            pvars.push(pv);
        }
        let body = if let Some(be) = lam.child_rule("BodyExpr")
            && let Some(ble) = be.child_rule("BlockExpr")
        {
            self.lower_block_expr(ble, &env2, &scope2)?.expr
        } else {
            unit()
        };
        Ok(TypedExpr::scalar(self.lift_closure(pvars, body, scope)))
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
            if let Some(re) = ie.child_rule("ReturnExpr")
                && let Some(e) = re.child_rule("Expr")
            {
                let t = self.lower_expr(e, env, scope)?;
                return Ok(TypedExpr {
                    expr: if_else(cond, t.expr, unit()),
                    ..t
                });
            }
            let then_t = if let Some(te) = ie.child_rule("ThenExpr")
                && let Some(ble) = te.child_rule("BlockExpr")
            {
                self.lower_block_expr(ble, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            let mut else_t = if let Some(eb) = ie.child_rule("BlockExpr") {
                self.lower_block_expr(eb, env, scope)?
            } else {
                TypedExpr::scalar(unit())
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
                    TypedExpr::scalar(unit())
                };
                else_t = TypedExpr {
                    expr: if_else(ec, et.expr, else_t.expr),
                    is_float: et.is_float || else_t.is_float,
                    is_array: et.is_array || else_t.is_array,
                    is_str: et.is_str || else_t.is_str,
                    elem_float: et.elem_float || else_t.elem_float,
                };
            }
            return Ok(TypedExpr {
                expr: if_else(cond, then_t.expr, else_t.expr),
                is_float: then_t.is_float || else_t.is_float,
                is_array: then_t.is_array || else_t.is_array,
                is_str: then_t.is_str || else_t.is_str,
                elem_float: then_t.elem_float || else_t.elem_float,
            });
        }

        if let Some(lam) = be.child_rule("Lambda") {
            return self.lower_lambda(lam, env, scope);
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
            let body = self.lower_match_rules(&sv, &rules, env, &s2)?;
            return Ok(TypedExpr::scalar(let_in(sv, scrut, body)));
        }

        if let Some(oe) = be.child_rule("OpExpr") {
            return self.lower_op_expr(oe, false, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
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
                for (op_n, rhs_n) in ops[1..].iter().zip(pres[2..].iter()) {
                    let r = self.lower_prefix_expr(rhs_n, is_ntl, env, scope)?;
                    pairs.push((op_n.collect_text().trim().to_owned(), r));
                }
                let mut pos = 0;
                fold_infix(
                    rhs_first,
                    &pairs,
                    1,
                    &mut pos,
                    &|op| match op {
                        "||" => (1, false),
                        "&&" => (2, false),
                        "==" | "!=" | "<" | "<=" | ">" | ">=" => (4, false),
                        "+" | "-" | "++" => (6, false),
                        "*" | "/" | "%" => (7, false),
                        _ => (5, false),
                    },
                    &mut combine_koka_op,
                )
            };
            return self.lower_assign(pres[0], is_ntl, rhs, env, scope);
        }
        let first = self.lower_prefix_expr(pres[0], is_ntl, env, scope)?;
        if ops.is_empty() {
            return Ok(first);
        }
        let mut pairs = Vec::with_capacity(ops.len());
        for (op_n, rhs_n) in ops.into_iter().zip(pres.into_iter().skip(1)) {
            let r = self.lower_prefix_expr(rhs_n, is_ntl, env, scope)?;
            pairs.push((op_n.collect_text().trim().to_owned(), r));
        }
        let mut pos = 0;
        Ok(fold_infix(
            first,
            &pairs,
            1,
            &mut pos,
            &|op| match op {
                "||" => (1, false),
                "&&" => (2, false),
                "==" | "!=" | "<" | "<=" | ">" | ">=" => (4, false),
                "+" | "-" | "++" => (6, false),
                "*" | "/" | "%" => (7, false),
                _ => (5, false),
            },
            &mut |l, op, r| combine_koka_op(l, op, r),
        ))
    }

    fn lower_assign(
        &mut self,
        lhs_pre: &CstNode,
        is_ntl: bool,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let a_kind = if is_ntl { "NtlAppExpr" } else { "AppExpr" };
        let Some(ae) = lhs_pre.child_rule(a_kind) else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let indexers = ae.child_rules("Indexer");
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
            if indexers.len() == 1
                && let Some(idx_e) = indexers[0].child_rule("Expr")
            {
                let arr_t = self.lower_atom(atom, env, scope)?;
                let idx = self.lower_expr(idx_e, env, scope)?.expr;
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArraySet,
                    vec![arr_t.expr, idx, rhs.expr],
                )));
            }
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_prefix_expr(
        &mut self,
        pre: &CstNode,
        is_ntl: bool,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let a_kind = if is_ntl { "NtlAppExpr" } else { "AppExpr" };
        let mut cur = self.lower_app_expr(pre.child_rule(a_kind).unwrap(), env, scope)?;
        for po in pre.child_rules("PrefixOp").into_iter().rev() {
            if po.text.trim() == "!" {
                cur = TypedExpr::scalar(if_else(cur.expr, bool_lit(false), bool_lit(true)));
            }
        }
        Ok(cur)
    }

    fn lower_app_expr(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let atom = ae.child_rule("Atom").ok_or("AppExpr missing Atom")?;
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

        // `while { cond } body`
        if suffixes.len() >= 2
            && let Some(ic) = atom.child_rule("IdCon")
            && ic.collect_text().trim() == "while"
            && suffixes[0].kind == "Block"
            && suffixes[1].kind == "Block"
        {
            let cond = self.lower_block(suffixes[0], env, scope)?.expr;
            let body = self.lower_block(suffixes[1], env, scope)?.expr;
            return Ok(TypedExpr::scalar(while_loop(cond, body)));
        }

        let mut cur = if suffixes.first().is_some_and(|s| s.kind == "Applier")
            && let Some(ic) = atom.child_rule("IdCon")
        {
            let raw = ic.collect_text().trim().to_owned();
            let args = self.extract_applier_args(suffixes[0], env, scope)?;
            self.lower_koka_call(ic, &raw, args, env)?
        } else {
            self.lower_atom(atom, env, scope)?
        };

        let start = usize::from(
            suffixes.first().is_some_and(|s| s.kind == "Applier")
                && atom.child_rule("IdCon").is_some(),
        );
        for s in &suffixes[start..] {
            match s.kind.as_str() {
                "DotSuffix" => {
                    cur = self.apply_dot_suffix(cur, s, env, scope)?;
                }
                "Indexer" => {
                    if let Some(e) = s.child_rule("Expr") {
                        let idx = self.lower_expr(e, env, scope)?.expr;
                        let is_arr = cur.is_array;
                        let elem_flt = cur.elem_float;
                        cur = TypedExpr {
                            expr: prim(
                                if is_arr {
                                    PrimOp::ArrayGet
                                } else {
                                    PrimOp::StrByteAt
                                },
                                vec![cur.expr, idx],
                            ),
                            is_float: elem_flt,
                            is_array: false,
                            is_str: false,
                            elem_float: false,
                        };
                    }
                }
                "Applier" => {
                    let args = self.extract_applier_args(s, env, scope)?;
                    cur = TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                        cur.expr,
                        args.into_iter().map(|a| a.expr).collect(),
                    ));
                }
                _ => {}
            }
        }
        Ok(cur)
    }

    fn apply_dot_suffix(
        &mut self,
        recv: TypedExpr,
        ds: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let method_node = ds.child_rule("IdCon").unwrap_or(ds);
        let method = method_node.collect_text().trim().to_owned();
        let extra = if let Some(ap) = ds.child_rule("Applier") {
            self.extract_applier_args(ap, env, scope)?
        } else {
            Vec::new()
        };
        if self.plans.contains_key(&typeck::key(method_node)) {
            let mut all_args = vec![recv];
            all_args.extend(extra);
            return self.lower_koka_call(method_node, &method, all_args, env);
        }
        match method.as_str() {
            "show" => Ok(TypedExpr::text(prim(PrimOp::IntToStr, vec![recv.expr]))),
            "vector" => Ok(TypedExpr::scalar(recv.expr)),
            "length" => Ok(TypedExpr::scalar(if recv.is_array {
                prim(PrimOp::ArrayLen, vec![recv.expr])
            } else {
                prim(PrimOp::StrLen, vec![recv.expr])
            })),
            "int" => Ok(TypedExpr::scalar(if recv.is_float {
                prim(PrimOp::FloatToInt, vec![recv.expr])
            } else {
                recv.expr
            })),
            "float64" => Ok(TypedExpr::float(if recv.is_float {
                recv.expr
            } else {
                prim(PrimOp::IntToFloat, vec![recv.expr])
            })),
            _ => {
                let mut all_args = vec![recv];
                all_args.extend(extra);
                self.lower_koka_call(method_node, &method, all_args, env)
            }
        }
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
            let mut given: Vec<Option<FrontendExpr>> =
                args.into_iter().map(|a| Some(a.expr)).collect();
            let mut out = Vec::with_capacity(plan_args.len());
            for a in &plan_args {
                out.push(match a {
                    Arg::Given(i) => given
                        .get_mut(*i)
                        .and_then(Option::take)
                        .unwrap_or_else(unit),
                    Arg::Implicit(v) => self.lower_implicit(node, v, env)?,
                });
            }
            let fallback_float = self.mod_fns.values().any(|(s, f)| *s == sym && *f);
            return Ok(typed_by(app(sym, out), &ret, fallback_float));
        }
        Ok(match self.resolve(node, raw, env)? {
            Resolved::Local(Binding::LocalFn {
                sym,
                caps,
                ret_float,
            }) => {
                let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                full_args.extend(args.into_iter().map(|a| a.expr));
                TypedExpr {
                    expr: app(sym, full_args),
                    is_float: ret_float,
                    is_array: false,
                    is_str: false,
                    elem_float: false,
                }
            }
            Resolved::Local(b) => TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                self.eval_binding(&b).expr,
                arg_exprs(args),
            )),
            Resolved::Func { sym, ret_float } => TypedExpr {
                expr: app(sym, arg_exprs(args)),
                is_float: ret_float,
                is_array: false,
                is_str: false,
                elem_float: false,
            },
            Resolved::Ctor { sym, tag, .. } => {
                TypedExpr::scalar(make_con(tag, sym, arg_exprs(args)))
            }
            Resolved::EffectOp(label) => TypedExpr::scalar(perform(None, label, arg_exprs(args))),
            Resolved::Builtin(name) => self
                .lower_builtin_call(&name, args)
                .ok_or_else(|| unresolved_name(node))?,
        })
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
            ImplicitVal::Local(name) => match env.get(name) {
                Some(Binding::Val { var: v, .. }) => Ok(var(v)),
                Some(Binding::MutCell { cell, .. }) => Ok(prim(PrimOp::RefGet, vec![var(cell)])),
                Some(Binding::LocalFn { sym, caps, .. }) => Ok(mimoid_lang_common::ir::closure(
                    sym,
                    caps.iter().map(var).collect(),
                )),
                None => Err(unresolved_name(node)),
            },
            ImplicitVal::Global { sym, arity, args } => {
                let direct = args.len() == *arity
                    && args.iter().enumerate().all(|(i, a)| *a == Arg::Given(i));
                if direct {
                    return Ok(mimoid_lang_common::ir::closure(sym, Vec::new()));
                }
                let params: Vec<String> = (0..*arity)
                    .map(|i| self.fresh.fresh(&format!("_ip{i}")))
                    .collect();
                let mut caps = Vec::new();
                let mut cap_vals = Vec::new();
                let mut call_args = Vec::with_capacity(args.len());
                for a in args {
                    match a {
                        Arg::Given(i) => call_args.push(var(&params[*i])),
                        Arg::Implicit(iv) => {
                            let c = self.fresh.fresh("_ic");
                            cap_vals.push(self.lower_implicit(node, iv, env)?);
                            call_args.push(var(&c));
                            caps.push(c);
                        }
                    }
                }
                let wrapper = self.fresh.fresh("_imp");
                let mut full = caps;
                full.extend(params);
                self.funcs
                    .push(simple_fn(&wrapper, false, full, app(sym, call_args)));
                Ok(mimoid_lang_common::ir::closure(wrapper, cap_vals))
            }
        }
    }

    /// The functions the lowering matches by name; `None` when the arity does not match.
    fn lower_builtin_call(&mut self, raw: &str, args: Vec<TypedExpr>) -> Option<TypedExpr> {
        match raw {
            "println" | "print" => {
                let s = match args.into_iter().next() {
                    Some(a) if a.is_str => a.expr,
                    Some(a) if a.is_float => prim(
                        PrimOp::IntToStr,
                        vec![prim(PrimOp::FloatToInt, vec![a.expr])],
                    ),
                    Some(a) => prim(PrimOp::IntToStr, vec![a.expr]),
                    None => str_lit(""),
                };
                if raw == "print" {
                    return Some(TypedExpr::scalar(mimoid_lang_common::ir::rt_putstr(s)));
                }
                Some(TypedExpr::scalar(rt_println(s, &mut self.fresh)))
            }
            "show" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                Some(TypedExpr::text(if a.is_str {
                    a.expr
                } else {
                    prim(PrimOp::IntToStr, vec![a.expr])
                }))
            }
            "sqrt" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                let fe = promote_if_needed(a.expr, a.is_float, true);
                Some(TypedExpr::float(prim(PrimOp::FSqrt, vec![fe])))
            }
            "abs" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                if a.is_float {
                    return Some(TypedExpr::float(prim(PrimOp::FAbs, vec![a.expr])));
                }
                let av = self.fresh.fresh("_abs");
                Some(TypedExpr::scalar(let_in(
                    &av,
                    a.expr,
                    if_else(
                        prim(PrimOp::Lt, vec![var(&av), int(0)]),
                        prim(PrimOp::Neg, vec![var(&av)]),
                        var(&av),
                    ),
                )))
            }
            "floor" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                let xv = self.fresh.fresh("_fx");
                let tv = self.fresh.fresh("_ft");
                let fe = promote_if_needed(a.expr, a.is_float, true);
                let trunc = prim(
                    PrimOp::IntToFloat,
                    vec![prim(PrimOp::FloatToInt, vec![var(&xv)])],
                );
                Some(TypedExpr::float(let_in(
                    &xv,
                    fe,
                    let_in(
                        &tv,
                        trunc,
                        if_else(
                            if_else(
                                prim(PrimOp::FEq, vec![var(&tv), var(&xv)]),
                                bool_lit(true),
                                prim(PrimOp::FGe, vec![var(&xv), float_lit(0.0)]),
                            ),
                            var(&tv),
                            prim(PrimOp::FSub, vec![var(&tv), float_lit(1.0)]),
                        ),
                    ),
                )))
            }
            "ceiling" | "ceil" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                let xv = self.fresh.fresh("_cx");
                let tv = self.fresh.fresh("_ct");
                let fe = promote_if_needed(a.expr, a.is_float, true);
                let trunc = prim(
                    PrimOp::IntToFloat,
                    vec![prim(PrimOp::FloatToInt, vec![var(&xv)])],
                );
                Some(TypedExpr::float(let_in(
                    &xv,
                    fe,
                    let_in(
                        &tv,
                        trunc,
                        if_else(
                            if_else(
                                prim(PrimOp::FEq, vec![var(&tv), var(&xv)]),
                                bool_lit(true),
                                prim(PrimOp::FLt, vec![var(&xv), float_lit(0.0)]),
                            ),
                            var(&tv),
                            prim(PrimOp::FAdd, vec![var(&tv), float_lit(1.0)]),
                        ),
                    ),
                )))
            }
            "float64" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                Some(TypedExpr::float(promote_if_needed(
                    a.expr, a.is_float, true,
                )))
            }
            "vector" if args.len() == 2 => {
                let elem_flt = args[1].is_float;
                let expr = prim(
                    PrimOp::ArrayNew,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                );
                Some(if elem_flt {
                    TypedExpr::float_array(expr)
                } else {
                    TypedExpr::array(expr)
                })
            }
            "int" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                Some(TypedExpr::scalar(if a.is_float {
                    prim(PrimOp::FloatToInt, vec![a.expr])
                } else {
                    a.expr
                }))
            }
            "round" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                let rv = self.fresh.fresh("_rnd");
                Some(TypedExpr::scalar(let_in(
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
                )))
            }
            "throw" | "throw-exn" => {
                let a = args
                    .into_iter()
                    .next()
                    .map(|x| x.expr)
                    .unwrap_or_else(|| int(1));
                Some(TypedExpr::scalar(throw_expr(a)))
            }
            "resume" if !args.is_empty() => Some(TypedExpr::scalar(resume_expr(
                args.into_iter().next().unwrap().expr,
            ))),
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
            if let Some(e) = arg.child_rule("Expr") {
                out.push(self.lower_expr(e, env, scope)?);
            } else if let Some(ae) = arg.child_rule("AExpr")
                && let Some(e) = ae.child_rule("Expr")
            {
                out.push(self.lower_expr(e, env, scope)?);
            }
        }
        Ok(out)
    }

    fn lower_atom(
        &mut self,
        atom: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(lit) = atom.child_rule("Literal") {
            return lower_koka_literal(lit);
        }
        if let Some(te) = atom.child_rule("TupleExpr") {
            let aes = te.child_rules("AExpr");
            if aes.is_empty() {
                return Ok(TypedExpr::scalar(unit()));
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
                let v = self
                    .lower_expr(ae.child_rule("Expr").unwrap(), env, scope)?
                    .expr;
                cur = make_con(TAG_CONS, "Cons", vec![v, cur]);
            }
            return Ok(TypedExpr::scalar(cur));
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
                None => {}
            }
            return match self.resolve(ic, &raw, env)? {
                Resolved::Local(b) => Ok(self.eval_binding(&b)),
                Resolved::Ctor { sym, tag, .. } => {
                    Ok(TypedExpr::scalar(make_con(tag, sym, Vec::new())))
                }
                Resolved::EffectOp(label) => {
                    Ok(TypedExpr::scalar(perform(None, label, Vec::new())))
                }
                Resolved::Func { sym, ret_float } => Ok(TypedExpr {
                    expr: app(sym, Vec::new()),
                    is_float: ret_float,
                    is_array: false,
                    is_str: false,
                    elem_float: false,
                }),
                // A builtin function is matched only where it is called.
                Resolved::Builtin(_) => Err(unresolved_name(ic)),
            };
        }
        Ok(TypedExpr::scalar(unit()))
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
                is_str: false,
                elem_float: self.float_elem_vars.contains(v),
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
                elem_float: self.float_elem_vars.contains(cell),
            },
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
                        elem_float: false,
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

    fn lower_match_rules(
        &mut self,
        sv: &str,
        rules: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let arm_funcs = Rc::new(RefCell::new(Vec::new()));
        let err_slot: ErrSlot = Rc::new(RefCell::new(None));
        let mut arms: Vec<PatArm<'static>> = Vec::new();
        for mr in rules {
            let pat = self.lower_pattern(mr.child_rule("Pattern").unwrap())?;
            let guards = mr.child_rule("Guards").unwrap();
            let arm_ble = guards
                .child_rule("BlockExpr")
                .or_else(|| {
                    guards
                        .child_rule("GuardBar")
                        .and_then(|gb| gb.child_rule("BlockExpr"))
                })
                .cloned();
            let arm_blk = guards.child_rule("Block").cloned();
            let af = arm_funcs.clone();
            let err_c = err_slot.clone();
            let oe = env.clone();
            let sub_state = self.sub_ctx();

            arms.push((
                pat,
                None,
                Box::new(move |p_env, p_scope, fr| {
                    let mut sub = sub_state.into_ctx(fr.clone());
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
                    let e = if let Some(ref ble) = arm_ble {
                        keep_first_error(
                            &err_c,
                            sub.lower_block_expr(ble, &env2, p_scope).map(|t| t.expr),
                        )
                    } else if let Some(ref blk) = arm_blk {
                        keep_first_error(
                            &err_c,
                            sub.lower_block(blk, &env2, p_scope).map(|t| t.expr),
                        )
                    } else {
                        unit()
                    };
                    *fr = sub.fresh;
                    af.borrow_mut().extend(sub.funcs);
                    e
                }),
            ));
        }
        let empty = BTreeMap::new();
        let res = compile_pat_arms(sv, arms, &empty, scope, &mut self.fresh);
        self.funcs.extend(arm_funcs.borrow_mut().drain(..));
        take_error(&err_slot)?;
        Ok(res)
    }

    fn lower_pattern(&mut self, pn: &CstNode) -> Result<Pat, String> {
        self.lower_pat_atom(pn.child_rule("PatAtom").unwrap())
    }

    fn lower_pat_atom(&mut self, pa: &CstNode) -> Result<Pat, String> {
        if let Some(tok) = pa
            .children
            .iter()
            .find(|c| c.is_token && c.kind == "ConTok")
        {
            let cname = tok.text.clone();
            let nps = pa.child_rules("NamedPattern");
            let mut arg_pats = Vec::with_capacity(nps.len());
            for np in nps {
                arg_pats.push(self.lower_pattern(np.child_rule("Pattern").unwrap())?);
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
            let Resolved::Ctor { sym, tag, .. } = self.resolve(tok, &cname, &BTreeMap::new())?
            else {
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
                FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
                _ => Pat::Wild,
            });
        }
        if let Some(qi) = pa.child_rule("QIdentifier") {
            let v = qi.collect_text().trim().to_owned();
            if let Some(inner_p) = pa.child_rule("Pattern") {
                return Ok(Pat::As(v, Box::new(self.lower_pattern(inner_p)?)));
            }
            return Ok(Pat::Var(v));
        }
        if pa.has_token("(") {
            let nps = pa.child_rules("NamedPattern");
            if nps.is_empty() {
                return Ok(Pat::Wild);
            }
            if nps.len() == 1 {
                return self.lower_pattern(nps[0].child_rule("Pattern").unwrap());
            }
            let mut args = Vec::with_capacity(nps.len());
            for np in nps {
                args.push(self.lower_pattern(np.child_rule("Pattern").unwrap())?);
            }
            let (tag, cname) = match args.len() {
                2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
                3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
                4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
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
            .push(simple_fn(&lam_name, false, full_params, body));
        mimoid_lang_common::ir::closure(lam_name, caps.into_iter().map(var).collect())
    }
}

/// The result of a call whose type the checker inferred (ADR 0061).
fn typed_by(expr: FrontendExpr, ret: &Ty, fallback_float: bool) -> TypedExpr {
    let (head, args) = ret.spine();
    let con = |t: &Ty, c: &str| matches!(t, Ty::Con(x) if x == c);
    let is_vector = con(head, "vector") && args.len() == 1;
    TypedExpr {
        expr,
        is_float: fallback_float || con(ret, "float64"),
        is_array: is_vector,
        is_str: con(ret, "string"),
        elem_float: is_vector && con(args[0], "float64"),
    }
}

fn promote_if_needed(e: FrontendExpr, is_flt: bool, want_flt: bool) -> FrontendExpr {
    if want_flt && !is_flt {
        prim(PrimOp::IntToFloat, vec![e])
    } else {
        e
    }
}

fn combine_koka_op(l: TypedExpr, op: &str, r: TypedExpr) -> TypedExpr {
    match op {
        "&&" => TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false))),
        "||" => TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr)),
        "++" => TypedExpr::text(prim(PrimOp::Append, vec![l.expr, r.expr])),
        "+" | "-" | "*" | "/" => {
            let is_f = l.is_float || r.is_float;
            let le = promote_if_needed(l.expr, l.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let pop = match (op, is_f) {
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
                expr: prim(pop, vec![le, re]),
                is_float: is_f,
                is_array: false,
                is_str: false,
                elem_float: false,
            }
        }
        "%" => TypedExpr::scalar(prim(PrimOp::Mod, vec![l.expr, r.expr])),
        "==" | "!=" | "<" | "<=" | ">" | ">=" => {
            let is_f = l.is_float || r.is_float;
            let le = promote_if_needed(l.expr, l.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let pop = match (op, is_f) {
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
            TypedExpr::scalar(prim(pop, vec![le, re]))
        }
        _ => l,
    }
}

fn lower_koka_literal(lit: &CstNode) -> Result<TypedExpr, String> {
    if let Some(tok) = find_token_kind(lit, "FloatLit") {
        let clean: String = tok.text.chars().filter(|c| *c != '_').collect();
        let v: f64 = clean
            .parse()
            .map_err(|e| format!("bad Koka float '{}': {e}", tok.text))?;
        return Ok(TypedExpr::float(float_lit(v)));
    }
    if let Some(tok) = find_token_kind(lit, "IntLit") {
        let clean: String = tok.text.chars().filter(|c| *c != '_').collect();
        let v = if let Some(h) = clean
            .strip_prefix("0x")
            .or_else(|| clean.strip_prefix("0X"))
        {
            i64::from_str_radix(h, 16).map_err(|e| format!("bad hex '{clean}': {e}"))?
        } else {
            clean
                .parse::<i64>()
                .map_err(|e| format!("bad int '{clean}': {e}"))?
        };
        return Ok(TypedExpr::scalar(int(v)));
    }
    if let Some(tok) = find_token_kind(lit, "CharLit") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        return Ok(TypedExpr::scalar(int(unescape_string(inner)
            .chars()
            .next()
            .map(|c| c as i64)
            .unwrap_or(0))));
    }
    if let Some(tok) = find_token_kind(lit, "StringLit") {
        let inner = tok
            .text
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(&tok.text);
        return Ok(TypedExpr::text(str_lit(unescape_string(inner))));
    }
    Ok(TypedExpr::scalar(int(0)))
}

pub(crate) fn collect_stmt_seqs<'a>(node: &'a CstNode, out: &mut Vec<&'a CstNode>) {
    for ch in &node.children {
        if ch.kind == "StatementSeq" {
            out.push(ch);
            collect_stmt_seqs(ch, out);
        }
    }
}

/// The parameters of a definition: name, whether declared `float64`, whether declared a
/// `vector`, and whether implicit (`?name`, bound as `name` and `?name`, ADR 0061).
fn extract_koka_params(params: &CstNode) -> Vec<(String, bool, bool, bool)> {
    let mut out = Vec::new();
    for p in params.child_rules("Parameter") {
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
            continue;
        };
        let ty = annot.map(|t| t.collect_text()).unwrap_or_default();
        out.push((name, ty.contains("float"), ty.contains("vector"), implicit));
    }
    out
}

/// Bind a parameter by its name, and an implicit one also as `?name`.
fn bind_param(env: &mut BTreeMap<String, Binding>, name: String, implicit: bool, b: Binding) {
    if implicit {
        env.insert(format!("?{name}"), b.clone());
    }
    env.insert(name, b);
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

fn expr_has_resume(e: &FrontendExpr) -> bool {
    match e {
        FrontendExpr::Resume(_) => true,
        FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
            expr_has_resume(value) || expr_has_resume(body)
        }
        FrontendExpr::Force(inner) | FrontendExpr::Throw(inner) => expr_has_resume(inner),
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => expr_has_resume(cond) || expr_has_resume(then_br) || expr_has_resume(else_br),
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_has_resume(scrutinee)
                || alts.iter().any(|a| expr_has_resume(&a.body))
                || default.as_deref().is_some_and(expr_has_resume)
        }
        FrontendExpr::Join { body, cont, .. } => expr_has_resume(body) || expr_has_resume(cont),
        FrontendExpr::While { cond, body } => expr_has_resume(cond) || expr_has_resume(body),
        _ => false,
    }
}
