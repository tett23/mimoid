//! CST -> `FrontendCoreModule` lowering for Idris 2 via `libpeghs` (`Idris2.hpeg`).

use mimoid::frontend_ir::{
    CafDecl, CycleMode, FrontendCoreModule, FrontendExpr, FrontendFunc, OriginId, PrimOp,
    RuntimeOrigin,
};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms_or};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::escape;
use mimoid_lang_common::exact;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, call_closure, case_expr, clean_sym, float_lit, if_else,
    int, let_in, make_con, make_mimoid_entry, make_module, match_fail, prim, rt_println, simple_fn,
    str_lit, unit, var,
};
use mimoid_lang_common::lazy_value;
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind, generated_symbol,
    qualified_symbol,
};
use mimoid_lang_common::peghs::{
    CstNode, PeghsGrammar, unknown_module, unresolved_name, unsupported_declaration,
    unsupported_expression, unsupported_literal, unsupported_pattern,
};
use mimoid_lang_common::types::Dict;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

mod blocks;
mod check;
mod classes;
mod coverage;
mod dependent;
mod desugar;
mod dpair;
pub mod elab_evidence;
mod erased;
mod hole;
mod implicits;
mod math;
mod number;
mod quote;
mod show;
mod strings;
mod tables;
mod text;
mod with;

use strings::{StrPart, extract_str_lit, str_lit_parts};

const IDRIS2_GRAMMAR: &str = include_str!("../grammar/Idris2.hpeg");
const IDRIS2_TRIVIA: &[&str] = &["Ws", "Comment", "DocCommentTok"];

/// The symbol of a constructor and its tag.
type CtorTag = (String, u32);

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NOTHING: u32 = 102;
const TAG_JUST: u32 = 103;
const TAG_TUPLE2: u32 = 104;
const TAG_LEFT: u32 = 107;
const TAG_RIGHT: u32 = 108;
const TAG_SM_NODE: u32 = 109;

/// Top-level namespaces of the Idris 2 standard libraries (`prelude`, `base`, `contrib`,
/// `network`, `linear`). An `import` of a module under one of them that is not among the
/// inputs is skipped instead of reported as an unknown module, until a later ADR adds the
/// standard library (ADR 0052). A module among the inputs with the same name takes precedence.
pub const STDLIB_NAMESPACES: &[&str] = &[
    "Prelude",
    "Builtin",
    "PrimIO",
    "Data",
    "Control",
    "System",
    "Decidable",
    "Language",
    "Text",
    "Debug",
    "Deriving",
    "Syntax",
    "Network",
];

pub(super) fn is_stdlib_module(path: &ModulePath) -> bool {
    path.0
        .first()
        .is_some_and(|m| STDLIB_NAMESPACES.contains(&m.as_str()))
}

/// What the thunk of a lazy value does when it needs its own value: the message of the first
/// origin of the module.
const LAZY_CYCLE: CycleMode = CycleMode::BlackholeAt(OriginId(0));
const LAZY_CYCLE_MESSAGE: &str = "idris2: a lazy value needs its own value\n";

/// The operators with a lowering of their own when no definition is in scope.
const BUILTIN_OPS: &[&str] = &[
    "$", "<|>", "<$>", "$>", "<$", "::", "<>>", "&&", "||", "++", "+", "-", "*", "/", "div", "mod",
    ".&.", ".|.", "xor", "shiftL", "shiftR", "==", "/=", "<", "<=", ">", ">=",
];

/// The operators whose meaning depends on the type of the operands.
const TYPED_OPS: &[&str] = &[
    "$>", "<$", "++", "+", "-", "*", "/", "div", "mod", "==", "/=", "<", "<=", ">", ">=",
];

/// Names of the standard library that resolve but have no implementation.
const UNIMPLEMENTED: &[&str] = &[
    "compare",
    "either",
    "sum",
    "decToMaybe",
    "shift",
    "modeStr",
    "ok",
    "runIdentity",
];

/// Values of the standard library that have no implementation.
const STANDARD_HANDLES: &[&str] = &["stdin", "stdout", "stderr", "getErrno"];

const STDLIB_CTORS: &[(&str, usize)] = &[
    ("Z", 0),
    ("S", 1),
    ("LT", 0),
    ("EQ", 0),
    ("GT", 0),
    ("MkPair", 2),
    ("MkUnit", 0),
    (":::", 2),
    ("Yes", 1),
    ("No", 1),
    ("Open", 0),
    ("Equal", 0),
    ("App", 0),
    ("PrefixMinus", 0),
    ("User", 1),
    ("MkBounded", 3),
    ("MkBounds", 4),
    ("Refl", 0),
    ("FZ", 0),
    ("FS", 1),
    ("LTEZero", 0),
    ("LTESucc", 1),
    ("RTrue", 0),
    (":<", 2),
    ("Lin", 0),
    ("Evidence", 2),
    ("Element", 2),
    ("MkIORes", 2),
    ("FHandle", 1),
    ("MkDPair", 2),
    ("Id", 1),
    ("RFalse", 1),
    ("EmptyFC", 0),
    ("Read", 0),
    ("Write", 0),
    ("ReadWrite", 0),
    ("Append", 0),
    ("MkReaderT", 1),
    ("MkWriterT", 1),
    ("MkStateT", 1),
    ("MkRWST", 1),
    ("MkST", 1),
    ("All", 0),
    ("Any", 0),
    ("SetWrapper", 1),
    ("IsNonEmpty", 0),
];

fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(IDRIS2_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache Idris2 grammar".to_owned())
}

pub(super) fn erased_implicit_env(ty: &mimoid_lang_common::types::Ty) -> BTreeMap<String, Binding> {
    let mut env = BTreeMap::new();
    erased::bind_implicits(ty, &mut env);
    env
}

fn erased_implicit_env_opt(
    ty: Option<&mimoid_lang_common::types::Ty>,
) -> BTreeMap<String, Binding> {
    ty.map(erased_implicit_env).unwrap_or_default()
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, IDRIS2_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The Idris 2 frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse: |src| parse(&src.text),
    collect_interface: |src, cst, idx| collect_interface(&src.path, cst, idx),
    compile_source: |src, cst, idx, is_entry, env| {
        compile_source(&src.path, cst, idx, is_entry, env)
    },
    dump_cst,
    compile_library: None,
    infer: None,
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    match grammar()?.parse_cst(source, IDRIS2_TRIVIA) {
        Ok(out) => Ok(out.cst),
        Err(e) => Err(strings::unclosed_string(source).unwrap_or(e)),
    }
}

/// The module and names one file defines (ADR 0052). Functions are public when their type
/// claim says `export` or `public export`; constructors when their `data` says
/// `public export`. Each `import public M` is listed as a `NameKind::Module` name whose name
/// and symbol are the dotted path of `M`. Each `namespace` is a module of its own, with
/// the namespace path appended to the module path (ADR 0056).
pub fn collect_interface(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
) -> Result<ModuleInterface, String> {
    let module = module_path_of(path, cst);
    let mut ctx = LowerCtx::new(module.clone(), input_index, Rc::new(NameEnv::default()));
    let (top_decls, decl_blocks) = match cst.child_rule("Block") {
        Some(blk) => collect_top_decls_with_blocks(blk, &module)?,
        None => (Vec::new(), blocks::BlockMap::new()),
    };
    ctx.decl_blocks = Rc::new(decl_blocks);
    ctx.register_top_decls(&top_decls);
    ctx.build_tables(&top_decls, false)?;
    let hidden = ctx.export_tables(&top_decls);
    let functions = ctx
        .mod_fns
        .iter()
        .map(|((m, name), (symbol, arity, public))| {
            let kind = if *arity == 0 {
                NameKind::Value
            } else {
                NameKind::Function { arity: *arity }
            };
            (
                m,
                ExportedName {
                    name: name.clone(),
                    symbol: symbol.clone(),
                    kind,
                    public: *public,
                },
            )
        });
    let ctors = ctx.known_ctors.iter().map(|(key, (symbol, tag, arity))| {
        (
            &key.0,
            ExportedName {
                name: key.1.clone(),
                symbol: symbol.clone(),
                kind: NameKind::Constructor {
                    tag: *tag,
                    arity: *arity,
                },
                public: ctx.public_ctors.contains(key),
            },
        )
    });
    let reexports = imports_of(cst)
        .into_iter()
        .filter(|imp| imp.public)
        .map(|imp| {
            (
                &module,
                ExportedName {
                    name: imp.path.dotted(),
                    symbol: imp.path.dotted(),
                    kind: NameKind::Module,
                    public: true,
                },
            )
        });
    let mut by_module: BTreeMap<ModulePath, Vec<ExportedName>> = ctx
        .file_modules
        .iter()
        .map(|m| (m.clone(), Vec::new()))
        .collect();
    for (m, n) in functions
        .chain(ctors)
        .chain(reexports)
        .chain(hidden.iter().map(|(m, n)| (m, n.clone())))
    {
        by_module.entry(m.clone()).or_default().push(n);
    }
    Ok(ModuleInterface {
        input_index,
        modules: by_module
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
    compile_source_with_evidence(path, cst, input_index, is_entry, env, None)
}

/// Compile one Idris 2 module with optional verified `%runElab` expression evidence (ADR 0440).
pub fn compile_source_with_evidence(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
    is_entry: bool,
    env: &NameEnv,
    elab_evidence: Option<elab_evidence::ElabContext>,
) -> Result<FrontendCoreModule, String> {
    let module = module_path_of(path, cst);
    let mut ctx = LowerCtx::new(module, input_index, Rc::new(env.clone()));
    ctx.elab_evidence = elab_evidence.map(Rc::new);
    ctx.lower_program(cst, is_entry)?;
    ctx.name_builtin_functions();
    let mut module = make_module("idris2", ctx.ctors, ctx.funcs);
    module.cafs = ctx
        .cafs
        .into_iter()
        .map(|func| CafDecl { func, origin: None })
        .collect();
    if module.ctors.iter().any(|c| c.name == lazy_value::LAZY) {
        module.origins = vec![RuntimeOrigin {
            cyclic_message: LAZY_CYCLE_MESSAGE.to_owned(),
        }];
    }
    Ok(module)
}

/// The module path of a file: its `module` header, else its file stem (ADR 0052).
fn module_path_of(path: &Path, cst: &CstNode) -> ModulePath {
    cst.child_rule("ProgHdr")
        .and_then(|hdr| hdr.child_rule("NamespaceId"))
        .map(|nid| ModulePath::from_dotted(nid.collect_text().trim()))
        .unwrap_or_else(|| {
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Main");
            ModulePath::from_dotted(stem)
        })
}

/// One `import [public] A.B [as C]` of the header.
struct ImportDecl<'a> {
    node: &'a CstNode,
    public: bool,
    path: ModulePath,
    alias: Option<String>,
}

fn imports_of(cst: &CstNode) -> Vec<ImportDecl<'_>> {
    let Some(blk) = cst
        .child_rule("ProgHdr")
        .and_then(|hdr| hdr.child_rule("Block"))
    else {
        return Vec::new();
    };
    blk.find_all("Import")
        .into_iter()
        .filter_map(|node| {
            let ids = node.child_rules("NamespaceId");
            let path = ModulePath::from_dotted(ids.first()?.collect_text().trim());
            let alias = ids.get(1).map(|a| a.collect_text().trim().to_owned());
            Some(ImportDecl {
                node,
                public: node.has_token("public"),
                path,
                alias,
            })
        })
        .collect()
}

/// `Q.name` with a capitalized qualifier `Q` (`A.B.f` -> `("A.B", "f")`).
fn split_qualified(raw: &str) -> Option<(&str, &str)> {
    if let Some((q, rest)) = raw.split_once("..") {
        return (q.starts_with(|c: char| c.is_ascii_uppercase()) && !rest.is_empty())
            .then_some((q, &raw[q.len() + 1..]));
    }
    let (q, name) = raw.rsplit_once('.')?;
    (q.starts_with(|c: char| c.is_ascii_uppercase()) && !name.is_empty()).then_some((q, name))
}

/// The names an `import` brings into a module (ADR 0052).
#[derive(Debug, Default)]
struct ImportScope {
    /// Modules whose public names are visible unqualified, in import order, without duplicates.
    unqualified: Vec<ModulePath>,
    /// Qualifier (`A.B` or an `as` alias) -> module.
    qualifiers: BTreeMap<String, ModulePath>,
    /// Qualifiers of skipped standard-library imports; `Q.f` falls back to the builtin `f`.
    stdlib_qualifiers: BTreeSet<String>,
    /// Qualifiers of skipped standard-library imports -> their target module path (ADR 0457).
    stdlib_aliases: BTreeMap<String, ModulePath>,
    /// The skipped standard-library modules.
    stdlib: BTreeSet<String>,
}

/// What a name refers to (ADR 0052 resolution order).
enum Resolved {
    Local(Binding),
    Fn {
        sym: String,
        arity: usize,
        ret_float: bool,
    },
    Ctor {
        sym: String,
        tag: u32,
        arity: usize,
    },
    /// Not defined by the program: one of the builtins the lowering matches by name, or
    /// unresolved if no builtin handles it.
    Builtin(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IoMode {
    /// Produce an action value (a 1-arg closure taking `()`), or any non-`IO` value.
    Make,
    /// Run the `IO` action and return its inner value.
    Run,
}

#[derive(Debug, Clone)]
pub(super) enum Binding {
    Val {
        var: String,
        is_float: bool,
    },
    LocalFn {
        sym: String,
        caps: Vec<String>,
        arity: usize,
        ret_float: bool,
        returns_io: bool,
    },
    /// A name that has no value at run time.
    Erased(erased::Erased),
}

/// The number of the functions, the cached closures and the generated functions.
type Emitted = (usize, BTreeMap<(String, bool), String>, BTreeSet<String>);

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_float: bool,
    is_str: bool,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_str: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_str: false,
        }
    }

    fn text(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_str: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct FnSig {
    param_is_float: Vec<bool>,
    ret_is_float: bool,
    is_grammar: bool,
    /// The type of a local function.
    ty: Option<mimoid_lang_common::types::Ty>,
    /// Whether the function has the quantity 0.
    zero: bool,
}

/// `env` with the implicit arguments of a local function.
fn with_implicits(env: &BTreeMap<String, Binding>, sig: &FnSig) -> BTreeMap<String, Binding> {
    let mut env = env.clone();
    if let Some(ty) = &sig.ty {
        erased::bind_implicits(ty, &mut env);
    }
    env
}

/// What the lowering of pattern arms generated beside their bodies.
#[derive(Clone, Default)]
struct ArmOutput {
    funcs: Rc<RefCell<Vec<FrontendFunc>>>,
    ctors: Rc<RefCell<Vec<CtorRegistry>>>,
    err: Rc<RefCell<Option<String>>>,
}

/// The `>>=` that joins the actions of a `do` outside `IO`.
#[derive(Clone)]
struct DoMonad {
    iface: String,
    index: usize,
    dict: Dict,
}

/// The alternatives `| pattern => e` of a bind or of a `let`.
fn alternatives(n: &CstNode) -> Vec<&CstNode> {
    n.child_rule("Block")
        .map(|b| b.find_all("CaseAlt"))
        .unwrap_or_default()
}

/// The names that are declared `partial`, and the starts of the other declarations that are.
fn partial_decls(
    top_decls: &[(ModulePath, &CstNode)],
) -> (BTreeSet<(ModulePath, String)>, BTreeSet<usize>) {
    let (mut names, mut at) = (BTreeSet::new(), BTreeSet::new());
    let mut default = false;
    for (ns, td) in top_decls {
        if let Some(d) = td.child_rule("Directive") {
            if let Some(o) = d.child_rule("TotalityOpt") {
                default = o.has_token("partial");
            }
            continue;
        }
        let claim = td.child_rule("LocalClaim");
        let own = claim.or_else(|| td.child_rule("ImplDecl")).and_then(|d| {
            d.child_rules("VisOpt")
                .iter()
                .find_map(|v| v.child_rule("TotalityOpt"))
                .map(|o| o.has_token("partial"))
        });
        if !own.unwrap_or(default) {
            continue;
        }
        at.insert(td.span.start.offset);
        if let Some(tys) = claim.and_then(|c| c.child_rule("TyDecls")) {
            names.extend(
                tys.child_rules("Name")
                    .into_iter()
                    .map(|n| (ns.clone(), clean_idr_name(n))),
            );
        }
    }
    (names, at)
}

type LocalPassedImplicits = (
    Vec<(usize, implicits::ImplicitParam)>,
    Vec<implicits::ImplicitParam>,
    mimoid_lang_common::types::Ty,
);

type PassedImplicitsLowered = (Vec<FrontendExpr>, Vec<(String, FrontendExpr)>);

#[derive(Clone)]
struct LowerCtx {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    /// Constructors of this file: (module or namespace, source name) -> (symbol, tag, arity).
    known_ctors: BTreeMap<(ModulePath, String), (String, u32, usize)>,
    /// Constructors of this file declared by a `public export` data type.
    public_ctors: BTreeSet<(ModulePath, String)>,
    fn_sigs: BTreeMap<(ModulePath, String), FnSig>,
    /// Top-level fns: `(module or namespace, raw) -> (sym, arity, is_pub)`
    mod_fns: BTreeMap<(ModulePath, String), (String, usize, bool)>,
    eta_cache: BTreeMap<(String, bool), String>,
    /// The generated functions of the program so far, which the copies for the pattern arms
    /// share: the functions of every arm are kept.
    rt_emitted: Rc<RefCell<BTreeSet<String>>>,
    /// The constructors that the type of the value chose for a name in a pattern, by the start of
    /// the name, where the name alone gives another constructor.
    typed_ctors: Rc<RefCell<BTreeMap<usize, (String, u32)>>>,
    /// The modules that the types of the arguments chose for a name that several modules define,
    /// by the start of the name.
    typed_modules: Rc<RefCell<BTreeMap<usize, ModulePath>>>,
    module_path: ModulePath,
    /// The module and its `namespace`s, by full path (ADR 0056).
    file_modules: BTreeSet<ModulePath>,
    /// The module or `namespace` being lowered (ADR 0056).
    cur_ns: ModulePath,
    input_index: usize,
    /// Names of all inputs (ADR 0052).
    names: Rc<NameEnv>,
    imports: Rc<ImportScope>,
    in_grammar: bool,
    entry_target: Option<String>,
    /// The type tables of the program (ADR 0057).
    tables: Rc<tables::Tables>,
    /// Whether the function that is lowered has the quantity 0.
    zero_fn: bool,
    /// The parameters of the function that is lowered that have no value.
    erased_params: BTreeMap<String, erased::Kind>,
    /// Which arguments of the local functions have no value.
    local_zeros: BTreeMap<String, Vec<bool>>,
    /// Passed runtime implicit arguments, all eligible implicits, and full type of local functions,
    /// by generated sym (ADR 0336).
    local_passed_implicits: BTreeMap<String, LocalPassedImplicits>,
    /// What the type checker decided at nodes, by start offset (ADR 0057).
    decisions: Rc<check::Decisions>,
    /// Pattern-bound auto dictionary variable names per clause/arm start offset (ADR 0084).
    local_dicts: BTreeMap<usize, Vec<String>>,
    /// Whether the pattern being read is an argument of a clause with patterns after `|`, which
    /// decide what the applications of functions in it are.
    values_after_bar: bool,
    /// Operator fixities `(precedence, right_assoc)` in scope (ADR 0084).
    fixities: tables::FixityMap,
    /// The dictionary arguments of the function being lowered (ADR 0057).
    dict_params: Vec<String>,
    /// Whether the definition being lowered is `partial`.
    partial: bool,
    /// The GADT type constructor whose constructor declarations are currently being read.
    in_gadt_ctor: Option<String>,
    /// The `parameters` and `using` blocks around each declaration in one (ADR 0062).
    decl_blocks: Rc<blocks::BlockMap>,
    /// The `parameters` blocks of each function defined in one, outermost first, by symbol.
    fn_blocks: BTreeMap<String, Vec<usize>>,
    /// The explicit parameters of each `parameters` block.
    block_params: BTreeMap<usize, Vec<String>>,
    /// The `parameters` blocks of the definition being checked or lowered.
    cur_blocks: Vec<usize>,
    /// The functions without arguments that give a lazy value, which is made once.
    cafs: Vec<String>,
    /// Optional structured `%runElab` expression evidence verifier (ADR 0440).
    elab_evidence: Option<Rc<elab_evidence::ElabContext>>,
}

impl LowerCtx {
    fn new(module_path: ModulePath, input_index: usize, names: Rc<NameEnv>) -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("Cons", TAG_CONS, 2);
        ctors.register_fixed("Nothing", TAG_NOTHING, 0);
        ctors.register_fixed("Just", TAG_JUST, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("Left", TAG_LEFT, 1);
        ctors.register_fixed("Right", TAG_RIGHT, 1);
        ctors.register_fixed("_SMNode", TAG_SM_NODE, 4);

        Self {
            ctors,
            funcs: Vec::new(),
            fresh: Fresh::with_prefix(generated_symbol(&module_path, input_index, "")),
            known_ctors: BTreeMap::new(),
            public_ctors: BTreeSet::new(),
            fn_sigs: BTreeMap::new(),
            mod_fns: BTreeMap::new(),
            eta_cache: BTreeMap::new(),
            rt_emitted: Rc::default(),
            typed_ctors: Rc::default(),
            typed_modules: Rc::default(),
            file_modules: BTreeSet::from([module_path.clone()]),
            cur_ns: module_path.clone(),
            module_path,
            input_index,
            names,
            imports: Rc::new(ImportScope::default()),
            in_grammar: false,
            entry_target: None,
            tables: Rc::new(tables::Tables::default()),
            decisions: Rc::new(check::Decisions::default()),
            local_dicts: BTreeMap::new(),
            values_after_bar: false,
            fixities: tables::FixityMap::default(),
            dict_params: Vec::new(),
            partial: false,
            in_gadt_ctor: None,
            decl_blocks: Rc::new(blocks::BlockMap::new()),
            fn_blocks: BTreeMap::new(),
            block_params: BTreeMap::new(),
            cur_blocks: Vec::new(),
            cafs: Vec::new(),
            zero_fn: false,
            erased_params: BTreeMap::new(),
            local_zeros: BTreeMap::new(),
            local_passed_implicits: BTreeMap::new(),
            elab_evidence: None,
        }
    }

    /// A copy for lowering a pattern arm: same tables, no functions of its own yet.
    /// The state of what the lowering has emitted, for `discard_since`.
    fn emitted(&self) -> Emitted {
        (
            self.funcs.len(),
            self.eta_cache.clone(),
            self.rt_emitted.borrow().clone(),
        )
    }

    /// Drop the functions since `emitted`: they call a local function without what it captures.
    fn discard_since(&mut self, (funcs, eta_cache, rt_emitted): Emitted) {
        self.funcs.truncate(funcs);
        self.eta_cache = eta_cache;
        *self.rt_emitted.borrow_mut() = rt_emitted;
    }

    fn snapshot(&self) -> Self {
        Self {
            ctors: self.ctors.clone(),
            funcs: Vec::new(),
            fresh: self.fresh.clone(),
            known_ctors: self.known_ctors.clone(),
            public_ctors: self.public_ctors.clone(),
            fn_sigs: self.fn_sigs.clone(),
            mod_fns: self.mod_fns.clone(),
            eta_cache: BTreeMap::new(),
            rt_emitted: self.rt_emitted.clone(),
            typed_ctors: self.typed_ctors.clone(),
            typed_modules: self.typed_modules.clone(),
            module_path: self.module_path.clone(),
            file_modules: self.file_modules.clone(),
            cur_ns: self.cur_ns.clone(),
            input_index: self.input_index,
            names: self.names.clone(),
            imports: self.imports.clone(),
            in_grammar: self.in_grammar,
            entry_target: None,
            tables: self.tables.clone(),
            decisions: self.decisions.clone(),
            local_dicts: self.local_dicts.clone(),
            values_after_bar: self.values_after_bar,
            fixities: self.fixities.clone(),
            dict_params: self.dict_params.clone(),
            partial: self.partial,
            in_gadt_ctor: self.in_gadt_ctor.clone(),
            decl_blocks: self.decl_blocks.clone(),
            fn_blocks: self.fn_blocks.clone(),
            block_params: self.block_params.clone(),
            cur_blocks: self.cur_blocks.clone(),
            cafs: Vec::new(),
            zero_fn: self.zero_fn,
            erased_params: self.erased_params.clone(),
            local_zeros: self.local_zeros.clone(),
            local_passed_implicits: self.local_passed_implicits.clone(),
            elab_evidence: self.elab_evidence.clone(),
        }
    }

    /// Keep the constructors that a pattern-arm snapshot registered.
    fn merge_ctors(&mut self, ctors: &CtorRegistry) {
        for (name, &(tag, arity)) in &ctors.ctors {
            if !self.ctors.ctors.contains_key(name) {
                self.ctors.register_fixed(name.clone(), tag, arity);
            }
        }
    }

    /// The symbol of a name the lowering generates (ADR 0052).
    fn gen_sym(&self, name: &str) -> String {
        generated_symbol(&self.module_path, self.input_index, name)
    }

    /// Pass 1: register ADTs and function type signatures + arities.
    fn register_top_decls(&mut self, top_decls: &[(ModulePath, &CstNode)]) {
        self.register_fixities(top_decls);
        for (ns, td) in top_decls {
            self.file_modules.extend(
                ns.ancestors()
                    .take_while(|m| m.0.starts_with(&self.module_path.0))
                    .collect::<Vec<_>>(),
            );
            if let Some(dd) = td.child_rule("DataDecl") {
                self.register_data_decl(ns, dd);
            } else if td.child_rule("RecordDecl").is_some() || td.child_rule("IfaceDecl").is_some()
            {
                self.register_record_and_iface(ns, td);
            } else if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let mut sig = parse_fn_sig(tyd.child_rule("TypeExpr"));
                sig.zero = erased::is_zero(lc);
                let is_pub = lc
                    .find_all("VisOption")
                    .iter()
                    .any(|v| v.has_token("export"));
                for nm in tyd.child_rules("Name") {
                    let raw = clean_idr_name(nm);
                    let sym = qualified_symbol(ns, &raw);
                    let key = (ns.clone(), raw);
                    self.fn_sigs.insert(key.clone(), sig.clone());
                    self.mod_fns
                        .insert(key, (sym, sig.param_is_float.len(), is_pub));
                }
            } else if let Some(def) = td.child_rule("Definition")
                && let Some(lhs) = extract_clause_lhs(def, &self.fixities)
            {
                let arity = lhs.explicit_arity();
                let raw = lhs.head;
                let sym = qualified_symbol(ns, &raw);
                self.mod_fns
                    .entry((ns.clone(), raw))
                    .or_insert((sym, arity, false));
            }
        }
        self.register_blocks(top_decls);
    }

    /// Resolve the header's imports against the inputs (ADR 0052): a module among the
    /// inputs brings its public names and, one level deep, those of its `import public`
    /// modules; a skipped standard-library module brings nothing; any other module is an
    /// unknown module.
    fn resolve_imports(&mut self, root: &CstNode) -> Result<(), String> {
        let mut scope = ImportScope::default();
        let add = |scope: &mut ImportScope, path: &ModulePath, qualifier: String| {
            if !scope.unqualified.contains(path) {
                scope.unqualified.push(path.clone());
            }
            scope.qualifiers.insert(qualifier, path.clone());
        };
        for imp in imports_of(root) {
            let qualifier = imp.alias.clone().unwrap_or_else(|| imp.path.dotted());
            if imp.path == self.module_path {
                continue;
            }
            if self.names.has_module(&imp.path) {
                add(&mut scope, &imp.path, qualifier);
                let reexports: Vec<ModulePath> = self.names.modules[&imp.path]
                    .names
                    .iter()
                    .filter(|n| n.public && matches!(n.kind, NameKind::Module))
                    .map(|n| ModulePath::from_dotted(&n.symbol))
                    .filter(|p| self.names.has_module(p) && *p != self.module_path)
                    .collect();
                for p in reexports {
                    add(&mut scope, &p, p.dotted());
                }
            } else if is_stdlib_module(&imp.path) {
                scope
                    .stdlib_aliases
                    .insert(qualifier.clone(), imp.path.clone());
                scope.stdlib_qualifiers.insert(qualifier);
                scope.stdlib.insert(imp.path.dotted());
            } else {
                return Err(unknown_module(imp.node, &imp.path.dotted()));
            }
        }
        self.imports = Rc::new(scope);
        Ok(())
    }

    /// The constructor `name` of `module` as seen from this module: every constructor of
    /// this module, only public ones of another module.
    fn module_ctor(&self, module: &ModulePath, name: &str) -> Option<(String, u32, usize)> {
        if self.file_modules.contains(module) {
            return self
                .known_ctors
                .get(&(module.clone(), name.to_owned()))
                .cloned();
        }
        let n = self
            .names
            .lookup_public_kind(module, name, |k| matches!(k, NameKind::Constructor { .. }))?;
        match n.kind {
            NameKind::Constructor { tag, arity } => Some((n.symbol.clone(), tag, arity)),
            _ => None,
        }
    }

    /// The function or value `name` of `module` as seen from this module.
    fn module_fn(&self, module: &ModulePath, name: &str) -> Option<Resolved> {
        if self.file_modules.contains(module) {
            let key = (module.clone(), name.to_owned());
            return self.mod_fns.get(&key).map(|(sym, arity, _)| Resolved::Fn {
                sym: sym.clone(),
                arity: *arity,
                ret_float: self.fn_sigs.get(&key).is_some_and(|s| s.ret_is_float),
            });
        }
        let n = self.names.lookup_public_kind(module, name, |k| {
            matches!(k, NameKind::Function { .. } | NameKind::Value)
        })?;
        let arity = match n.kind {
            NameKind::Function { arity } => arity,
            _ => 0,
        };
        Some(Resolved::Fn {
            sym: n.symbol.clone(),
            arity,
            ret_float: false,
        })
    }

    /// A name of `module`: a constructor, else a function or value.
    fn module_name(&self, module: &ModulePath, name: &str) -> Option<Resolved> {
        match self.module_ctor(module, name) {
            Some((sym, tag, arity)) => Some(Resolved::Ctor { sym, tag, arity }),
            None => self.module_fn(module, name),
        }
    }

    /// A builtin constructor: `Nil`, `Nothing`, `Just`, `Left` and `Right` with their fixed
    /// tags, and the standard-library constructors of `STDLIB_CTORS`.
    fn builtin_ctor(&mut self, name: &str) -> Option<(String, u32, usize)> {
        let fixed = match name {
            "Nil" => Some((TAG_NIL, 0)),
            "Cons" => Some((TAG_CONS, 2)),
            "Nothing" => Some((TAG_NOTHING, 0)),
            "Just" => Some((TAG_JUST, 1)),
            "Left" => Some((TAG_LEFT, 1)),
            "Right" => Some((TAG_RIGHT, 1)),
            "MkPair" => return Some(("_Tuple2".to_owned(), TAG_TUPLE2, 2)),
            _ => None,
        };
        if let Some((tag, arity)) = fixed {
            return Some((name.to_owned(), tag, arity));
        }
        let &(_, arity) = STDLIB_CTORS.iter().find(|(n, _)| *n == name)?;
        let tag = self.ctors.get_or_register(name, arity);
        Some((name.to_owned(), tag, arity))
    }

    fn is_builtin_bool_ctor(&self, raw: &str) -> bool {
        matches!(raw, "True" | "False")
            && !self.known_ctors.keys().any(|(_, cname)| cname == raw)
            && !self
                .imports
                .unqualified
                .iter()
                .any(|m| self.module_ctor(m, raw).is_some())
    }

    /// The modules whose `name` a reference may mean when the innermost namespaces of this file have
    /// none: the types decide between them.
    fn modules_with(&self, name: &str) -> Vec<ModulePath> {
        let within = |m: &ModulePath| self.module_name(m, name).is_some();
        let around: Vec<ModulePath> = self
            .cur_ns
            .ancestors()
            .take_while(|m| self.file_modules.contains(m))
            .collect();
        if around.iter().any(within) {
            return Vec::new();
        }
        let own: Vec<ModulePath> = self
            .file_modules
            .iter()
            .filter(|m| within(m))
            .cloned()
            .collect();
        if !own.is_empty() {
            return own;
        }
        self.imports
            .unqualified
            .iter()
            .filter(|m| within(m))
            .cloned()
            .collect()
    }

    /// The single definition that the imports bring for `name`, chosen by `pick`. Two
    /// different definitions are an error when the name is used (ADR 0052 `I6`).
    fn imported<T>(
        &self,
        node: &CstNode,
        name: &str,
        pick: impl Fn(&Self, &ModulePath) -> Option<(String, T)>,
    ) -> Result<Option<T>, String> {
        let mut found: Vec<(ModulePath, String, T)> = Vec::new();
        for m in &self.imports.unqualified {
            if let Some((sym, v)) = pick(self, m)
                && !found.iter().any(|(_, s, _)| *s == sym)
            {
                found.push((m.clone(), sym, v));
            }
        }
        if found.len() > 1 {
            if is_stdlib_module(&self.module_path) {
                return Ok(Some(found.into_iter().next().unwrap().2));
            }
            return Err(format!(
                "{}:{}: ambiguous name `{name}` (imported from `{}` and `{}`)",
                node.span.start.line,
                node.span.start.column,
                found[0].0.dotted(),
                found[1].0.dotted(),
            ));
        }
        Ok(found.pop().map(|(_, _, v)| v))
    }

    /// The module that the qualifier `q` of `q.f` names (ADR 0052, ADR 0056 `I3`): a
    /// `namespace` of this file found from the current namespace outward, a module or
    /// `namespace` of this file by its full path, an imported module or alias, or a
    /// `namespace` inside an imported module or alias (`Lib.N` after `import Lib`).
    fn qualifier_module(&self, q: &str) -> Option<ModulePath> {
        let qual = ModulePath::from_dotted(q);
        let nested = self.cur_ns.ancestors().find_map(|a| {
            let p = ModulePath(a.0.iter().chain(&qual.0).cloned().collect());
            self.file_modules.contains(&p).then_some(p)
        });
        if nested.is_some() {
            return nested;
        }
        if self.file_modules.contains(&qual) {
            return Some(qual);
        }
        if let Some(m) = self.imports.qualifiers.get(q) {
            return Some(m.clone());
        }
        (1..qual.0.len()).rev().find_map(|k| {
            let base = self.imports.qualifiers.get(&qual.0[..k].join("."))?;
            let p = ModulePath(base.0.iter().chain(&qual.0[k..]).cloned().collect());
            self.names.has_module(&p).then_some(p)
        })
    }

    /// An unqualified name of this file, chosen by `pick` (ADR 0056 `I2`): the current
    /// namespace, then each enclosing one out to the module; else the single definition
    /// among the other `namespace`s of this file. Two different definitions there are an
    /// `ambiguous name` error when the name is used.
    fn own_name<T>(
        &self,
        node: &CstNode,
        name: &str,
        pick: impl Fn(&Self, &ModulePath) -> Option<(String, T)>,
    ) -> Result<Option<T>, String> {
        let chain: Vec<ModulePath> = self
            .cur_ns
            .ancestors()
            .take_while(|m| self.file_modules.contains(m))
            .collect();
        if let Some(v) = chain.iter().find_map(|m| pick(self, m).map(|(_, v)| v)) {
            return Ok(Some(v));
        }
        let mut found: Vec<(ModulePath, String, T)> = Vec::new();
        for m in self.file_modules.iter().filter(|m| !chain.contains(m)) {
            if let Some((sym, v)) = pick(self, m)
                && !found.iter().any(|(_, s, _)| *s == sym)
            {
                found.push((m.clone(), sym, v));
            }
        }
        if found.len() > 1 {
            if is_stdlib_module(&self.module_path) {
                return Ok(Some(found.into_iter().next().unwrap().2));
            }
            return Err(format!(
                "{}:{}: ambiguous name `{name}` (defined in `{}` and `{}`)",
                node.span.start.line,
                node.span.start.column,
                found[0].0.dotted(),
                found[1].0.dotted(),
            ));
        }
        Ok(found.pop().map(|(_, _, v)| v))
    }

    /// Resolve a reference (ADR 0052, ADR 0056): a qualified `Q.f` through a `namespace` or
    /// module of this file, an imported module or alias (or a `namespace` in one), or a
    /// skipped standard-library module (builtins); an unqualified name through locals, the
    /// namespaces of this file (`own_name`), the imports, then the builtins.
    fn resolve(
        &mut self,
        node: &CstNode,
        raw: &str,
        env: &BTreeMap<String, Binding>,
    ) -> Result<Resolved, String> {
        let typed = self
            .typed_modules
            .borrow()
            .get(&node.span.start.offset)
            .cloned();
        if let Some(r) = typed.and_then(|m| self.module_name(&m, raw)) {
            return Ok(r);
        }
        if let Some((q, name)) = split_qualified(raw) {
            if let Some(m) = self.qualifier_module(q) {
                if let Some(r) = self.module_name(&m, name) {
                    return Ok(r);
                }
                if is_stdlib_module(&self.module_path) {
                    return Ok(match self.builtin_ctor(name) {
                        Some((sym, tag, arity)) => Resolved::Ctor { sym, tag, arity },
                        None => Resolved::Builtin(name.to_owned()),
                    });
                }
                return Err(unresolved_name(node));
            }
            if self.imports.stdlib_qualifiers.contains(q)
                || is_stdlib_module(&ModulePath::from_dotted(q))
                || is_stdlib_module(&self.module_path)
            {
                return Ok(match self.builtin_ctor(name) {
                    Some((sym, tag, arity)) => Resolved::Ctor { sym, tag, arity },
                    None => Resolved::Builtin(name.to_owned()),
                });
            }
            return Err(unresolved_name(node));
        }
        if let Some(b) = env.get(raw) {
            return Ok(Resolved::Local(b.clone()));
        }
        if self.decisions.is_method(node) {
            return Ok(Resolved::Builtin(raw.to_owned()));
        }
        let own = self.own_name(node, raw, |ctx, m| {
            let r = ctx.module_name(m, raw)?;
            let sym = match &r {
                Resolved::Fn { sym, .. } | Resolved::Ctor { sym, .. } => sym.clone(),
                _ => return None,
            };
            Some((sym, r))
        })?;
        if let Some(r) = own {
            return Ok(r);
        }
        let imported = self.imported(node, raw, |ctx, m| {
            let r = ctx.module_name(m, raw)?;
            let sym = match &r {
                Resolved::Fn { sym, .. } | Resolved::Ctor { sym, .. } => sym.clone(),
                _ => return None,
            };
            Some((sym, r))
        })?;
        if let Some(r) = imported {
            return Ok(r);
        }
        Ok(match self.builtin_ctor(raw) {
            Some((sym, tag, arity)) => Resolved::Ctor { sym, tag, arity },
            None => Resolved::Builtin(raw.to_owned()),
        })
    }

    /// Resolve a constructor in a pattern: `Ok(None)` for an unqualified name that is not a
    /// constructor (a pattern variable); a qualified name must be a constructor.
    fn resolve_pat_ctor(
        &mut self,
        node: &CstNode,
        raw: &str,
    ) -> Result<Option<(String, u32)>, String> {
        if let Some(c) = self.typed_ctors.borrow().get(&node.span.start.offset) {
            return Ok(Some(c.clone()));
        }
        let qualified = split_qualified(raw).is_some();
        let found = if qualified {
            match self.resolve(node, raw, &BTreeMap::new())? {
                Resolved::Ctor { sym, tag, .. } => Some((sym, tag)),
                _ => None,
            }
        } else {
            let own = self.own_name(node, raw, |ctx, m| {
                let (sym, tag, _) = ctx.module_ctor(m, raw)?;
                Some((sym.clone(), (sym, tag)))
            })?;
            match own {
                Some(c) => Some(c),
                None => match self.imported(node, raw, |ctx, m| {
                    let (sym, tag, _) = ctx.module_ctor(m, raw)?;
                    Some((sym.clone(), (sym, tag)))
                })? {
                    Some(c) => Some(c),
                    None => self.builtin_ctor(raw).map(|(sym, tag, _)| (sym, tag)),
                },
            }
        };
        match found {
            Some(c) => Ok(Some(c)),
            None if is_stdlib_module(&self.module_path) => Ok(None),
            None if qualified || raw.starts_with(|c: char| c.is_ascii_uppercase()) => {
                Err(unresolved_name(node))
            }
            None => Ok(None),
        }
    }

    fn lower_program(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        self.resolve_imports(root)?;
        let root = &self.desugared(root)?;
        let Some(blk) = root.child_rule("Block") else {
            return Ok(());
        };
        let module = self.module_path.clone();
        let (top_decls, decl_blocks) = collect_top_decls_with_blocks(blk, &module)?;
        self.decl_blocks = Rc::new(decl_blocks);
        self.register_top_decls(&top_decls);
        self.build_tables(&top_decls, true)?;
        let decisions = self.check_program(&top_decls)?;
        self.decisions = Rc::new(decisions);
        let (partial_names, partial_at) = partial_decls(&top_decls);

        // Group consecutive Definition clauses sharing head name and namespace.
        let mut idx = 0;
        let mut impl_index = 0;
        while idx < top_decls.len() {
            let (ns, td) = &top_decls[idx];
            if let Some(def) = td.child_rule("Definition")
                && let Some(lhs) = extract_clause_lhs(def, &self.fixities)
            {
                let head = lhs.head;
                let mut group = vec![def];
                idx += 1;
                while idx < top_decls.len() {
                    let (ns2, td2) = &top_decls[idx];
                    if ns2 == ns
                        && let Some(def2) = td2.child_rule("Definition")
                        && extract_clause_lhs(def2, &self.fixities).is_some_and(|l| l.head == head)
                    {
                        group.push(def2);
                        idx += 1;
                    } else {
                        break;
                    }
                }
                self.cur_ns = ns.clone();
                self.partial = partial_names.contains(&(ns.clone(), head.clone()));
                self.lower_top_fn_group(&head, &group, is_entry)?;
                self.cur_ns = module.clone();
                continue;
            }
            self.cur_ns = ns.clone();
            self.partial = partial_at.contains(&td.span.start.offset);
            if let Some(rd) = td.child_rule("RecordDecl") {
                self.lower_record_decl(ns, rd);
            } else if let Some(id) = td.child_rule("IfaceDecl") {
                self.lower_iface_defaults(ns, id)?;
            } else if let Some(idecl) = td.child_rule("ImplDecl") {
                self.lower_impl_decl(ns, idecl, impl_index)?;
                impl_index += 1;
            } else if let Some(red) = td.child_rule("RunElabDecl") {
                self.lower_run_elab_decl(red);
            }
            self.cur_ns = module.clone();
            idx += 1;
        }

        if is_entry
            && let Some(ref target) = self.entry_target
            && !self.funcs.iter().any(|f| f.name == "mimoid_entry")
        {
            self.funcs.push(make_mimoid_entry(target));
        }
        Ok(())
    }

    /// The program without the forms that stand for others (ADR 0323).
    fn desugared(&mut self, root: &CstNode) -> Result<CstNode, String> {
        if let Some(blk) = root.child_rule("Block") {
            let (top_decls, _) = collect_top_decls_with_blocks(blk, &self.module_path)?;
            self.register_fixities(&top_decls);
        }
        let end = root.span.end.offset + 1;
        let module = self.module_path.0.join(".");
        Ok(desugar::desugar(root.clone(), &module, end, &self.fixities))
    }

    /// Register a constructor of this module under its qualified symbol; the tag is the
    /// `ctor_hash` of the symbol (ADR 0052).
    fn register_ctor(&mut self, ns: &ModulePath, cname: String, arity: usize, public: bool) {
        let sym = qualified_symbol(ns, &cname);
        let tag = self.ctors.get_or_register(&sym, arity);
        let key = (ns.clone(), cname);
        if public {
            self.public_ctors.insert(key.clone());
        }
        self.known_ctors.insert(key, (sym, tag, arity));
    }

    fn register_data_decl(&mut self, ns: &ModulePath, dd: &CstNode) {
        let public = dd
            .child_rule("DataVisOpt")
            .and_then(|v| v.child_rule("VisOption"))
            .is_some_and(|v| v.has_token("public"));
        if let Some(body) = dd.child_rule("DataDeclBody") {
            if let Some(sd) = body.child_rule("SimpleData") {
                for sc in sd.child_rules("SimpleCon") {
                    if let Some(dcn) = sc.child_rule("DataConstructorName") {
                        let cname = clean_idr_name(dcn);
                        let arity = sc.child_rules("ArgExpr").len();
                        self.register_ctor(ns, cname, arity, public);
                    }
                }
            }
            if let Some(gd) = body.child_rule("GadtData") {
                for cd in gd.find_all("ConDecl") {
                    let arity = count_explicit_args(cd.child_rule("TypeExpr"));
                    for dcn in cd.child_rules("DataConstructorName") {
                        let cname = clean_idr_name(dcn);
                        self.register_ctor(ns, cname, arity, public);
                    }
                }
            }
        }
    }

    fn lower_top_fn_group(
        &mut self,
        head: &str,
        clauses: &[&CstNode],
        is_entry: bool,
    ) -> Result<(), String> {
        let key = (self.cur_ns.clone(), head.to_owned());
        let sig = self.fn_sigs.get(&key).cloned().unwrap_or_default();
        let (sym, _, _) = self
            .mod_fns
            .get(&key)
            .cloned()
            .unwrap_or_else(|| (qualified_symbol(&self.cur_ns, head), 0, false));

        let arity = clauses
            .first()
            .and_then(|c| extract_clause_lhs(c, &self.fixities))
            .map(|l| l.explicit_arity())
            .unwrap_or(0);

        let dicts = self.dict_params_of(&sym);
        self.dict_params = dicts.clone();
        let mut scope: BTreeSet<String> = dicts.iter().cloned().collect();
        // The explicit parameters of the enclosing `parameters` blocks come first (ADR 0062).
        self.enter_blocks(&sym);
        let block_names = self.cur_params();
        let mut outer_env = erased_implicit_env_opt(self.tables.fn_types.get(&sym).map(|f| &f.ty));
        let passed_imps = self.tables.passed_implicits(&sym);
        let mut imp_vars = Vec::with_capacity(passed_imps.len());
        let mut imp_is_float = Vec::with_capacity(passed_imps.len());
        for (imp_idx, imp) in &passed_imps {
            let pv = self
                .fresh
                .fresh(&format!("_{}_imp{imp_idx}", clean_sym(head)));
            let is_flt =
                matches!(imp.ty, mimoid_lang_common::types::Ty::Con(ref c) if c == "Double");
            outer_env.insert(
                imp.name.clone(),
                Binding::Val {
                    var: pv.clone(),
                    is_float: is_flt,
                },
            );
            scope.insert(pv.clone());
            imp_vars.push(pv);
            imp_is_float.push(is_flt);
        }
        let mut pvars = Vec::with_capacity(block_names.len() + arity);
        for (i, n) in block_names.iter().enumerate() {
            let pv = self.fresh.fresh(&format!("_{}_bp{i}", clean_sym(head)));
            let b = Binding::Val {
                var: pv.clone(),
                is_float: sig.param_is_float.get(i).copied().unwrap_or(false),
            };
            outer_env.insert(blocks::param_key(n), b.clone());
            outer_env.insert(n.clone(), b);
            scope.insert(pv.clone());
            pvars.push(pv);
        }
        let nblock = pvars.len();
        for i in 0..arity {
            let pv = self.fresh.fresh(&format!("_{}_p{i}", clean_sym(head)));
            scope.insert(pv.clone());
            pvars.push(pv);
        }
        self.zero_fn = sig.zero;
        self.local_zeros.clear();
        self.erased_params.clear();
        if let Some(f) = self.tables.clone().fn_types.get(&sym) {
            self.erase_params(&pvars, &f.ty);
        }
        for (n, pv) in block_names.iter().zip(&pvars) {
            if let Some(&kind) = self.erased_params.get(pv) {
                let b = Binding::Erased(erased::Erased { kind, zero: true });
                outer_env.insert(blocks::param_key(n), b.clone());
                outer_env.insert(n.clone(), b);
            }
        }

        // One clause with fewer arguments than its declared type is applied to the rest
        // (`sh = show` for `sh : a -> String`, ADR 0062).
        let declared = self
            .mod_fns
            .get(&key)
            .map_or(0, |e| e.1)
            .saturating_sub(nblock);
        let extra: Vec<String> = if clauses.len() == 1 && arity < declared {
            (arity..declared)
                .map(|i| self.fresh.fresh(&format!("_{}_e{i}", clean_sym(head))))
                .collect()
        } else {
            Vec::new()
        };
        scope.extend(extra.iter().cloned());

        let prev_grammar = self.in_grammar;
        self.in_grammar = sig.is_grammar;
        let is_type_def = self
            .tables
            .type_defs
            .contains_key(&(self.cur_ns.clone(), head.to_owned()))
            || self
                .tables
                .type_list_defs
                .get(&(self.cur_ns.clone(), head.to_owned()))
                .is_some_and(|d| d.body_ty.is_some());
        let returns_io = self.fn_returns_io(&sym);
        let body_mode = if returns_io {
            IoMode::Run
        } else {
            IoMode::Make
        };
        let passed_imp_params: Vec<implicits::ImplicitParam> =
            passed_imps.into_iter().map(|(_, p)| p).collect();
        let body = if is_type_def {
            Ok(unit()) // ADR 0307: a function that gives a type
        } else if extra.is_empty() {
            self.lower_clause_list_with_implicits(
                clauses,
                &passed_imp_params,
                &imp_vars,
                &imp_is_float,
                &pvars[nblock..],
                sig.param_is_float.get(nblock..).unwrap_or(&[]),
                &outer_env,
                &scope,
                body_mode,
            )
        } else {
            self.lower_clause_applied(
                clauses[0],
                &pvars[nblock..],
                &extra,
                &outer_env,
                &scope,
                body_mode,
            )
        };
        pvars.extend(extra);
        self.cur_blocks.clear();
        self.zero_fn = false;
        let body = body?;
        self.in_grammar = prev_grammar;

        if is_entry
            && head == "main"
            && imp_vars.is_empty()
            && pvars.is_empty()
            && self.cur_ns == self.module_path
        {
            self.entry_target = Some(sym.clone());
        }
        self.dict_params = Vec::new();
        // Type arguments and `0` arguments are not passed (ADR 0057).
        let mask = self.erasure_mask(&sym).unwrap_or_default();
        let mut body = body;
        let mut params = dicts;
        params.extend(imp_vars);
        for (i, pv) in pvars.into_iter().enumerate() {
            if mask.get(i).copied().unwrap_or(false) {
                body = let_in(pv, unit(), body);
            } else {
                params.push(pv);
            }
        }
        let is_lazy = self
            .tables
            .fn_types
            .get(&sym)
            .is_some_and(|f| check::lazy::inside(&f.ty).is_some());
        if is_lazy && params.is_empty() {
            // The uses share one lazy value. The body of a function in the table of CAFs only
            // calls another one (ADR 0162).
            let once = mimoid_lang_common::names::derived_symbol(&sym, "once");
            self.funcs.push(simple_fn(&once, false, params, body));
            body = app(once, Vec::new());
            self.cafs.push(sym.clone());
            params = Vec::new();
        }
        self.funcs.push(simple_fn(sym, true, params, body));
        Ok(())
    }

    fn lower_clause_list(
        &mut self,
        clauses: &[&CstNode],
        pvars: &[String],
        param_is_float: &[bool],
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        self.lower_clause_list_in(
            clauses,
            pvars,
            param_is_float,
            outer_env,
            scope,
            IoMode::Make,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_clause_list_with_implicits(
        &mut self,
        clauses: &[&CstNode],
        passed_imps: &[implicits::ImplicitParam],
        imp_vars: &[String],
        imp_is_float: &[bool],
        pvars: &[String],
        param_is_float: &[bool],
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        let clauses: Vec<_> = clauses
            .iter()
            .filter_map(|cl| cl.child_rule("ClauseAt"))
            .map(|ca| (with::WithClause::outermost(ca), Vec::new()))
            .collect();
        self.lower_parsed_clauses_with_implicits(
            &clauses,
            passed_imps,
            imp_vars,
            imp_is_float,
            pvars,
            param_is_float,
            outer_env,
            scope,
            mode,
        )
    }

    fn lower_clause_list_in(
        &mut self,
        clauses: &[&CstNode],
        pvars: &[String],
        param_is_float: &[bool],
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        self.lower_clause_list_with_implicits(
            clauses,
            &[],
            &[],
            &[],
            pvars,
            param_is_float,
            outer_env,
            scope,
            mode,
        )
    }

    /// The clauses with the patterns that they have after `|`.
    fn lower_parsed_clauses_in(
        &mut self,
        clauses: &[(with::WithClause<'_>, with::WithPats<'_>)],
        pvars: &[String],
        param_is_float: &[bool],
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        self.lower_parsed_clauses_with_implicits(
            clauses,
            &[],
            &[],
            &[],
            pvars,
            param_is_float,
            outer_env,
            scope,
            mode,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_parsed_clauses_with_implicits(
        &mut self,
        clauses: &[(with::WithClause<'_>, with::WithPats<'_>)],
        passed_imps: &[implicits::ImplicitParam],
        imp_vars: &[String],
        imp_is_float: &[bool],
        pvars: &[String],
        param_is_float: &[bool],
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        let mut all_pvars: Vec<String> = imp_vars.to_vec();
        all_pvars.extend(pvars.iter().cloned());
        let mut all_floats: Vec<bool> = imp_is_float.to_vec();
        all_floats.extend(param_is_float.iter().copied());
        let mut parsed_clauses = Vec::with_capacity(clauses.len());
        let mut tested = Vec::new();
        for (clause, with_pats) in clauses {
            let mut explicit_pats = self.with_clause_pats(clause, with_pats)?;
            self.drop_erased(&mut explicit_pats, pvars);
            let (mut env, test) =
                self.with_implicit_names_excluding(clause.lhs, outer_env, passed_imps);
            let mut pats = Vec::with_capacity(passed_imps.len() + explicit_pats.len());
            if !passed_imps.is_empty() {
                let lhs_opt = extract_clause_lhs_from_ca(clause.lhs, &self.fixities);
                let imp_pats_nodes = lhs_opt
                    .as_ref()
                    .map(|l| implicits::match_lhs_implicit_pats(l, passed_imps))
                    .unwrap_or_else(|| {
                        passed_imps.iter().map(|p| (p.name.clone(), None)).collect()
                    });
                for (name, pat_opt) in imp_pats_nodes {
                    let pat = match pat_opt {
                        Some(p) => self.lower_pat(p)?,
                        None => Pat::Var(name.clone()),
                    };
                    if !matches!(&pat, Pat::Var(v) if v == &name) {
                        env.remove(&name);
                    }
                    pats.push(pat);
                }
            }
            pats.extend(explicit_pats);
            // An `impossible` clause matches no value.
            let runs = clause.rhs().is_some_and(|rhs| {
                rhs.child_rule("TypeExpr").is_some() || rhs.child_rule("WithStart").is_some()
            });
            if runs {
                tested.push((test, parsed_clauses.len()));
            }
            parsed_clauses.push((clause, env, pats, with_pats));
        }
        let tested: Vec<_> = tested
            .into_iter()
            .map(|(test, i)| (test, &parsed_clauses[i].2[imp_vars.len()..]))
            .collect();
        self.check_tested(&tested)?;

        if parsed_clauses.len() == 1
            && parsed_clauses[0]
                .2
                .iter()
                .all(|p| matches!(p, Pat::Var(_) | Pat::Wild))
        {
            let (clause, env, pats, with_pats) = &parsed_clauses[0];
            let mut env2 = env.clone();
            for (idx, (pat, pv)) in pats.iter().zip(all_pvars.iter()).enumerate() {
                if let Pat::Var(raw) = pat {
                    let is_flt = all_floats.get(idx).copied().unwrap_or(false);
                    erased::bind(&mut env2, raw, pv, is_flt);
                }
            }
            let frame = with::Frame {
                lhs: clause.lhs,
                pats: with_pats,
                params: pvars,
                param_is_float,
                outer: outer_env,
            };
            return self.lower_clause_rhs(clause.at, &frame, &env2, scope, mode);
        }

        // General multi-clause lowering via tuple + compile_pat_arms_or.
        let (scrut_expr, sv, s2) = if all_pvars.len() == 1 {
            (var(&all_pvars[0]), all_pvars[0].clone(), scope.clone())
        } else {
            let tv = self.fresh.fresh("_args");
            let mut s = scope.clone();
            s.insert(tv.clone());
            let tuple_e = self.build_tuple_expr(all_pvars.iter().map(var).collect());
            (tuple_e, tv, s)
        };

        let arm_funcs = Rc::new(RefCell::new(Vec::new()));
        let arm_ctors = Rc::new(RefCell::new(Vec::new()));
        let err_slot: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let mut arms: Vec<PatArm<'static>> = Vec::with_capacity(parsed_clauses.len());
        for (clause, clause_env, pats, with_pats) in parsed_clauses {
            let ca_off = clause.at.span.start.offset;
            let mut float_vars = BTreeSet::new();
            for (idx, p) in pats.iter().enumerate() {
                if all_floats.get(idx).copied().unwrap_or(false)
                    && let Pat::Var(raw) = p
                {
                    float_vars.insert(raw.clone());
                }
            }
            let combined_pat = if pats.len() == 1 {
                pats.into_iter().next().unwrap()
            } else {
                self.build_tuple_pat(pats)
            };
            let at = clause.at.clone();
            let lhs = clause.lhs.clone();
            let with_pats: Vec<CstNode> = with_pats.iter().map(|p| (*p).clone()).collect();
            let params = pvars.to_vec();
            let floats = param_is_float.to_vec();
            let oe = outer_env.clone();
            let arm_dicts = self.local_dicts.get(&ca_off).cloned().unwrap_or_default();
            let mut sub = self.snapshot();
            let af = arm_funcs.clone();
            let ac = arm_ctors.clone();
            let es = err_slot.clone();

            arms.push((
                combined_pat,
                None,
                Box::new(move |p_env, p_scope, fr| {
                    sub.fresh = fr.clone();
                    let mut env2 = clause_env.clone();
                    for (k, v) in p_env {
                        erased::bind(&mut env2, k, v, float_vars.contains(k));
                    }
                    for dv in &arm_dicts {
                        if let Some(Binding::Val { var: bvar, .. }) = env2.get(dv) {
                            sub.dict_params.push(bvar.clone());
                        }
                    }
                    let with_pats: Vec<&CstNode> = with_pats.iter().collect();
                    let frame = with::Frame {
                        lhs: &lhs,
                        pats: &with_pats,
                        params: &params,
                        param_is_float: &floats,
                        outer: &oe,
                    };
                    let e = sub
                        .lower_clause_rhs(&at, &frame, &env2, p_scope, mode)
                        .unwrap_or_else(|err| {
                            es.borrow_mut().get_or_insert(err);
                            unit() // ADR 0307: the error is reported below
                        });
                    *fr = sub.fresh;
                    af.borrow_mut().extend(sub.funcs);
                    ac.borrow_mut().push(sub.ctors);
                    e
                }),
            ));
        }

        let empty = BTreeMap::new();
        let compiled = compile_pat_arms_or(&sv, arms, match_fail(), &empty, &s2, &mut self.fresh);
        if let Some(err) = err_slot.borrow_mut().take() {
            return Err(err);
        }
        self.funcs.extend(arm_funcs.borrow_mut().drain(..));
        for c in arm_ctors.borrow_mut().drain(..) {
            self.merge_ctors(&c);
        }
        if all_pvars.len() == 1 {
            Ok(compiled)
        } else {
            Ok(let_in(sv, scrut_expr, compiled))
        }
    }

    /// The right side of the clause `ca`.
    fn lower_clause_rhs(
        &mut self,
        ca: &CstNode,
        frame: &with::Frame<'_>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        let Some(rhs) = ca.child_rule("ParseRHS") else {
            return Err(unsupported_expression(ca));
        };
        if rhs.child_rule("WithStart").is_some() {
            return self.lower_with(ca, frame, env, scope, mode);
        }
        self.lower_parse_rhs_in(rhs, env, scope, mode)
    }

    fn lower_parse_rhs_in(
        &mut self,
        rhs: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        let mut env_after = env.clone();
        if let Some(wb) = rhs.child_rule("WhereBlock")
            && let Some(blk) = wb
                .child_rule("BlockAfter")
                .or_else(|| wb.find_first("Block"))
        {
            env_after = self.lower_local_decls_block(blk, &env_after, scope)?;
        }
        if let Some(te) = rhs.child_rule("TypeExpr") {
            return Ok(self.lower_type_expr_in(te, &env_after, scope, mode)?.expr);
        }
        // An `impossible` clause, whose patterns match no value.
        Ok(unit()) // ADR 0307: `impossible`
    }

    fn lower_local_decls_block(
        &mut self,
        blk: &CstNode,
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, Binding>, String> {
        let mut env_after = outer_env.clone();
        let ns = self.cur_ns.clone();
        let items: Vec<&CstNode> = collect_top_decls_flattened(blk, &ns)?
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        let mut local_sigs: BTreeMap<String, FnSig> = BTreeMap::new();
        for it in &items {
            if let Some(lc) = it.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let sig = self.local_sig(lc, tyd);
                for nm in tyd.child_rules("Name") {
                    local_sigs.insert(clean_idr_name(nm), sig.clone());
                }
            }
        }

        let mut i = 0;
        while i < items.len() {
            if let Some(def) = items[i].child_rule("Definition")
                && let Some(lhs) = extract_clause_lhs(def, &self.fixities)
            {
                let arity = lhs.explicit_arity();
                let head = lhs.head;
                let mut group = vec![def];
                i += 1;
                while i < items.len() {
                    if let Some(def2) = items[i].child_rule("Definition")
                        && extract_clause_lhs(def2, &self.fixities).is_some_and(|l| l.head == head)
                    {
                        group.push(def2);
                        i += 1;
                    } else {
                        break;
                    }
                }
                let sig = local_sigs.get(&head).cloned().unwrap_or_default();
                if sig.zero {
                    env_after.insert(head, Binding::Erased(erased::Erased::ZERO));
                    continue;
                }
                let sym = self.fresh.fresh(&clean_sym(&head));
                let (all_imps, imp_need) = self
                    .decisions
                    .local_fn_implicits
                    .get(&group[0].span.start.offset)
                    .cloned()
                    .unwrap_or_default();
                let passed_imps: Vec<(usize, implicits::ImplicitParam)> = all_imps
                    .iter()
                    .enumerate()
                    .filter(|(idx, _)| imp_need.get(*idx).copied().unwrap_or(false))
                    .map(|(idx, p)| (idx, p.clone()))
                    .collect();
                let mut imp_vars = Vec::with_capacity(passed_imps.len());
                let mut imp_is_float = Vec::with_capacity(passed_imps.len());
                for (imp_idx, imp) in &passed_imps {
                    let pv = self
                        .fresh
                        .fresh(&format!("_{}_imp{imp_idx}", clean_sym(&head)));
                    let is_flt = matches!(imp.ty, mimoid_lang_common::types::Ty::Con(ref c) if c == "Double");
                    imp_vars.push(pv);
                    imp_is_float.push(is_flt);
                }
                let passed_imp_params: Vec<implicits::ImplicitParam> =
                    passed_imps.iter().map(|(_, p)| p.clone()).collect();
                if !passed_imps.is_empty() {
                    let full_ty = sig
                        .ty
                        .clone()
                        .unwrap_or(mimoid_lang_common::types::Ty::Undetermined);
                    self.local_passed_implicits
                        .insert(sym.clone(), (passed_imps, all_imps, full_ty));
                }
                let pvars: Vec<String> = (0..arity)
                    .map(|k| self.fresh.fresh(&format!("_{}_a{k}", clean_sym(&head))))
                    .collect();
                if let Some(ty) = &sig.ty {
                    self.erase_params(&pvars, ty);
                    let zeros = erased::explicit(ty).iter().map(Option::is_some).collect();
                    self.local_zeros.insert(sym.clone(), zeros);
                }
                let mut inner_scope = scope.clone();
                for pv in imp_vars.iter().chain(pvars.iter()) {
                    inner_scope.insert(pv.clone());
                }

                let returns_io = self.decisions.is_io_local_fn(group[0]);
                let body_mode = if returns_io {
                    IoMode::Run
                } else {
                    IoMode::Make
                };
                // Initial pass with caps = []
                env_after.insert(
                    head.clone(),
                    Binding::LocalFn {
                        sym: sym.clone(),
                        caps: Vec::new(),
                        arity,
                        ret_float: sig.ret_is_float,
                        returns_io,
                    },
                );
                let mut body_env = with_implicits(&env_after, &sig);
                for ((imp, pv), &is_flt) in
                    passed_imp_params.iter().zip(&imp_vars).zip(&imp_is_float)
                {
                    body_env.insert(
                        imp.name.clone(),
                        Binding::Val {
                            var: pv.clone(),
                            is_float: is_flt,
                        },
                    );
                }
                let prev_g = self.in_grammar;
                self.in_grammar = sig.is_grammar;
                let before = self.emitted();
                let tmp_body = self.lower_clause_list_with_implicits(
                    &group,
                    &passed_imp_params,
                    &imp_vars,
                    &imp_is_float,
                    &pvars,
                    &sig.param_is_float,
                    &body_env,
                    &inner_scope,
                    body_mode,
                )?;
                let mut bound: BTreeSet<String> = pvars.iter().cloned().collect();
                bound.extend(imp_vars.iter().cloned());
                let mut fvs = BTreeSet::new();
                collect_free_vars(&tmp_body, &bound, &mut fvs);
                let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();

                let final_body = if caps.is_empty() {
                    tmp_body
                } else {
                    self.discard_since(before);
                    env_after.insert(
                        head.clone(),
                        Binding::LocalFn {
                            sym: sym.clone(),
                            caps: caps.clone(),
                            arity,
                            ret_float: sig.ret_is_float,
                            returns_io,
                        },
                    );
                    let mut body_env = with_implicits(&env_after, &sig);
                    for ((imp, pv), &is_flt) in
                        passed_imp_params.iter().zip(&imp_vars).zip(&imp_is_float)
                    {
                        body_env.insert(
                            imp.name.clone(),
                            Binding::Val {
                                var: pv.clone(),
                                is_float: is_flt,
                            },
                        );
                    }
                    self.lower_clause_list_with_implicits(
                        &group,
                        &passed_imp_params,
                        &imp_vars,
                        &imp_is_float,
                        &pvars,
                        &sig.param_is_float,
                        &body_env,
                        &inner_scope,
                        body_mode,
                    )?
                };
                self.in_grammar = prev_g;

                let mut full_params = caps;
                full_params.extend(imp_vars);
                full_params.extend(pvars);
                self.funcs
                    .push(simple_fn(sym, false, full_params, final_body));
                continue;
            }
            i += 1;
        }
        Ok(env_after)
    }

    fn lower_type_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_type_expr_in(node, env, scope, IoMode::Make)
    }

    fn lower_type_expr_in(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        if let Some(e) = node.child_rule("Expr") {
            if node.child_rule("BindSymbol").is_some() {
                // The type of a function, which has no value at run time.
                return Ok(TypedExpr::scalar(unit())); // ADR 0307: a type
            }
            return self.lower_expr_in(e, env, scope, mode);
        }
        if let Some(b) = node.child_rule("Binder") {
            if let Some(lam) = b.child_rule("Lam") {
                return self
                    .lower_with_steps_mode(node, mode, |ctx, _| ctx.lower_lam(lam, env, scope));
            }
            // The other binders write a type, which has no value at run time.
            return Ok(TypedExpr::scalar(unit())); // ADR 0307: a type
        }
        Err(unsupported_expression(node))
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_expr_in(node, env, scope, IoMode::Make)
    }

    fn lower_expr_in(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        if let Some(l) = node.child_rule("Let") {
            return self
                .lower_with_steps_mode(node, mode, |ctx, m| ctx.lower_let(l, env, scope, m));
        }
        if let Some(oe) = node.child_rule("OpExpr") {
            return self.lower_op_expr(oe, env, scope, mode);
        }
        if let Some(r) = node.child_rule("Rewrite")
            && let Some(body) = r.child_rule("TypeExpr")
        {
            // The equality changes the type of the body, not its value.
            return self.lower_with_steps_mode(node, mode, |ctx, m| {
                ctx.lower_type_expr_in(body, env, scope, m)
            });
        }
        if elab_evidence::is_run_elab_expr(node) {
            return self.lower_run_elab_expr(node, env, scope, mode);
        }
        Err(unsupported_expression(form(node)))
    }

    fn lower_run_elab_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        _scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let Some(check::Decision::ElabTerm(term)) = self.decision(node) else {
            return Err(unsupported_expression(form(node)));
        };
        let e = self.lower_with_steps_mode(node, mode, |ctx, _| {
            Ok(TypedExpr::scalar(ctx.lower_elab_term(node, &term, env)?))
        })?;
        Ok(
            if mode == IoMode::Run && self.decisions.implied(node).is_none() {
                TypedExpr::scalar(self.run_action(e.expr))
            } else {
                e
            },
        )
    }

    fn lower_elab_term(
        &mut self,
        at: &CstNode,
        term: &elab_evidence::ElabTerm,
        env: &BTreeMap<String, Binding>,
    ) -> Result<FrontendExpr, String> {
        use elab_evidence::ElabTerm;
        let line = at.span.start.line;
        let col = at.span.start.column;
        match term {
            ElabTerm::Int(n) => Ok(int(*n)),
            ElabTerm::Nat(n) => i64::try_from(*n)
                .map(int)
                .map_err(|_| format!("{line}:{col}: `%runElab` Nat literal out of range")),
            ElabTerm::Bool(b) => Ok(bool_lit(*b)),
            ElabTerm::Str(s) => Ok(str_lit(s.clone())),
            ElabTerm::Unit => Ok(unit()), // ADR 0307: ElabTerm::Unit is the verified unit term
            ElabTerm::Local { name, .. } => match env.get(name) {
                Some(Binding::Val { var: v, .. }) => Ok(var(v.clone())),
                Some(Binding::LocalFn {
                    sym, caps, arity, ..
                }) => Ok(self.eta_closure(sym, caps.clone(), *arity)),
                Some(Binding::Erased(_)) => Err(format!(
                    "{line}:{col}: `%runElab` evidence references erased local `{name}`"
                )),
                None => Err(format!(
                    "{line}:{col}: `%runElab` evidence references unbound local `{name}`"
                )),
            },
            ElabTerm::Global(sym) => {
                if let Some((m, name)) = split_qualified(sym) {
                    let mp = ModulePath::from_dotted(m);
                    if let Some(Resolved::Fn {
                        sym: fsym, arity, ..
                    }) = self.module_fn(&mp, name)
                    {
                        return Ok(if arity == 0 {
                            app(fsym, Vec::new())
                        } else {
                            self.eta_closure(&fsym, Vec::new(), arity)
                        });
                    }
                    if let Some((csym, tag, arity)) = self.module_ctor(&mp, name)
                        && arity == 0
                    {
                        return Ok(make_con(tag, csym, Vec::new()));
                    }
                    return Err(format!(
                        "{line}:{col}: `%runElab` evidence references unavailable global `{sym}`"
                    ));
                }
                Err(format!(
                    "{line}:{col}: `%runElab` evidence global `{sym}` must be qualified"
                ))
            }
            ElabTerm::Ctor { sym, args } => {
                let (m, name) = split_qualified(sym).ok_or_else(|| {
                    format!(
                        "{line}:{col}: `%runElab` evidence constructor `{sym}` must be qualified"
                    )
                })?;
                let mp = ModulePath::from_dotted(m);
                let (csym, tag, arity) = self.module_ctor(&mp, name).ok_or_else(|| {
                    format!("{line}:{col}: `%runElab` evidence references unavailable constructor `{sym}`")
                })?;
                if args.len() != arity {
                    return Err(format!(
                        "{line}:{col}: `%runElab` constructor `{sym}` expects {arity} args, got {}",
                        args.len()
                    ));
                }
                let lowered = args
                    .iter()
                    .map(|a| self.lower_elab_term(at, a, env))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(make_con(tag, csym, lowered))
            }
            ElabTerm::App { func, args } => {
                let mut f_expr = self.lower_elab_term(at, func, env)?;
                let mut a_exprs = args
                    .iter()
                    .map(|a| self.lower_elab_term(at, a, env))
                    .collect::<Result<Vec<_>, _>>()?;
                if let ElabTerm::Global(sym) = func.as_ref()
                    && let Some((m, name)) = split_qualified(sym)
                    && let Some(Resolved::Fn {
                        sym: fsym, arity, ..
                    }) = self.module_fn(&ModulePath::from_dotted(m), name)
                    && a_exprs.len() == arity
                {
                    return Ok(app(fsym, a_exprs));
                }
                if a_exprs.is_empty() {
                    return Ok(f_expr);
                }
                for a in a_exprs.drain(..) {
                    f_expr = call_closure(f_expr, vec![a]);
                }
                Ok(f_expr)
            }
            ElabTerm::Let {
                name,
                erased,
                value,
                body,
                ..
            } => {
                let val_expr = self.lower_elab_term(at, value, env)?;
                let fresh = self.fresh.fresh(&format!("_elab_{}", clean_sym(name)));
                let mut inner = env.clone();
                if *erased {
                    inner.insert(name.clone(), Binding::Erased(erased::Erased::ZERO));
                } else {
                    inner.insert(
                        name.clone(),
                        Binding::Val {
                            var: fresh.clone(),
                            is_float: false,
                        },
                    );
                }
                let body_expr = self.lower_elab_term(at, body, &inner)?;
                Ok(let_in(fresh, val_expr, body_expr))
            }
            ElabTerm::Lam { param, body, .. } => {
                let pv = self.fresh.fresh(&format!("_elab_p_{}", clean_sym(param)));
                let mut free = Vec::new();
                let mut inner = env.clone();
                inner.insert(
                    param.clone(),
                    Binding::Val {
                        var: pv.clone(),
                        is_float: false,
                    },
                );
                let lam_body = self.lower_elab_term(at, body, &inner)?;
                for b in env.values() {
                    if let Binding::Val { var: v, .. } = b
                        && !free.contains(v)
                    {
                        free.push(v.clone());
                    }
                }
                let fn_sym = self.fresh.fresh("_elab_lam");
                let mut params = free.clone();
                params.push(pv);
                self.funcs
                    .push(simple_fn(fn_sym.clone(), false, params, lam_body));
                Ok(mimoid_lang_common::ir::closure(
                    fn_sym,
                    free.into_iter().map(var).collect(),
                ))
            }
            ElabTerm::List(items) => {
                let mut acc = make_con(TAG_NIL, "Nil", Vec::new());
                for item in items.iter().rev() {
                    let head = self.lower_elab_term(at, item, env)?;
                    acc = make_con(TAG_CONS, "Cons", vec![head, acc]);
                }
                Ok(acc)
            }
        }
    }

    fn lower_let(
        &mut self,
        l: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let nb = l.child_rule("NonEmptyBlock").unwrap();
        let body_te = l.child_rule("TypeExpr").unwrap();
        let lbs = nb.find_all("LetBlock");
        self.lower_let_blocks(&lbs, body_te, env, scope, mode)
    }

    fn lower_let_blocks(
        &mut self,
        lbs: &[&CstNode],
        tail_te: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let mut local_sigs = BTreeMap::new();
        for lb in lbs {
            if let Some(td) = lb.child_rule("TopDecl")
                && let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let sig = self.local_sig(lc, tyd);
                for nm in tyd.child_rules("Name") {
                    local_sigs.insert(clean_idr_name(nm), sig.clone());
                }
            }
        }
        self.lower_let_blocks_with_sigs(lbs, &local_sigs, tail_te, env, scope, mode)
    }

    fn lower_let_blocks_with_sigs(
        &mut self,
        lbs: &[&CstNode],
        local_sigs: &BTreeMap<String, FnSig>,
        tail_te: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        if lbs.is_empty() {
            return self.lower_type_expr_in(tail_te, env, scope, mode);
        }
        let lb = lbs[0];
        let rest = &lbs[1..];
        if let Some(binder) = lb.child_rule("LetBinder") {
            let lhs_e = binder.child_rule("Expr").unwrap();
            let rhs_te = binder.child_rules("TypeExpr").into_iter().last().unwrap();
            if erased::is_zero(binder) {
                let mut env = env.clone();
                erased::bind_zero(lhs_e, &mut env);
                return self
                    .lower_let_blocks_with_sigs(rest, local_sigs, tail_te, &env, scope, mode);
            }
            if let Some((head, arg_names)) = extract_let_fn_head(lhs_e) {
                let mut env2 = self.lower_let_fn_binder(
                    binder,
                    &head,
                    &arg_names,
                    rhs_te,
                    local_sigs.get(&head),
                    env,
                    scope,
                )?;
                let _ = &mut env2;
                return self
                    .lower_let_blocks_with_sigs(rest, local_sigs, tail_te, &env2, scope, mode);
            }
            let rhs = self.lower_type_expr(rhs_te, env, scope)?;
            let pat = self.lower_pat(lhs_e)?;
            let rest_owned: Vec<CstNode> = rest.iter().map(|n| (*n).clone()).collect();
            let sigs_owned = local_sigs.clone();
            let tail_owned = tail_te.clone();
            let oe = env.clone();
            let alts = alternatives(binder);
            return self.lower_let_pat_cont(
                (pat, lhs_e, &alts, true),
                rhs,
                &oe,
                scope,
                mode,
                move |sub, env2, s2| {
                    let rest_refs: Vec<&CstNode> = rest_owned.iter().collect();
                    sub.lower_let_blocks_with_sigs(
                        &rest_refs,
                        &sigs_owned,
                        &tail_owned,
                        env2,
                        s2,
                        mode,
                    )
                },
            );
        }
        if lb.child_rule("TopDecl").is_some() {
            let env2 = self.lower_local_decls_block(lb, env, scope)?;
            return self.lower_let_blocks_with_sigs(rest, local_sigs, tail_te, &env2, scope, mode);
        }
        self.lower_let_blocks_with_sigs(rest, local_sigs, tail_te, env, scope, mode)
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_let_fn_binder(
        &mut self,
        binder: &CstNode,
        head: &str,
        arg_names: &[String],
        rhs_te: &CstNode,
        sig_opt: Option<&FnSig>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, Binding>, String> {
        let sig = sig_opt.cloned().unwrap_or_default();
        let arity = arg_names.len();
        let sym = self.fresh.fresh(&clean_sym(head));
        let (all_imps, imp_need) = self
            .decisions
            .local_fn_implicits
            .get(&binder.span.start.offset)
            .cloned()
            .unwrap_or_default();
        let passed_imps: Vec<(usize, implicits::ImplicitParam)> = all_imps
            .iter()
            .enumerate()
            .filter(|(idx, _)| imp_need.get(*idx).copied().unwrap_or(false))
            .map(|(idx, p)| (idx, p.clone()))
            .collect();
        let mut imp_vars = Vec::with_capacity(passed_imps.len());
        let mut imp_is_float = Vec::with_capacity(passed_imps.len());
        for (imp_idx, imp) in &passed_imps {
            let pv = self
                .fresh
                .fresh(&format!("_{}_imp{imp_idx}", clean_sym(head)));
            let is_flt =
                matches!(imp.ty, mimoid_lang_common::types::Ty::Con(ref c) if c == "Double");
            imp_vars.push(pv);
            imp_is_float.push(is_flt);
        }
        let passed_imp_params: Vec<implicits::ImplicitParam> =
            passed_imps.iter().map(|(_, p)| p.clone()).collect();
        if !passed_imps.is_empty() {
            let full_ty = sig
                .ty
                .clone()
                .unwrap_or(mimoid_lang_common::types::Ty::Undetermined);
            self.local_passed_implicits
                .insert(sym.clone(), (passed_imps, all_imps, full_ty));
        }
        let returns_io = self.decisions.is_io_local_fn(binder);
        let body_mode = if returns_io {
            IoMode::Run
        } else {
            IoMode::Make
        };
        let pvars: Vec<String> = arg_names
            .iter()
            .enumerate()
            .map(|(k, a)| self.fresh.fresh(&format!("_{}_{k}", clean_sym(a))))
            .collect();
        let mut inner_scope = scope.clone();
        for pv in imp_vars.iter().chain(pvars.iter()) {
            inner_scope.insert(pv.clone());
        }
        let mut env_body = with_implicits(env, &sig);
        for ((imp, pv), &is_flt) in passed_imp_params.iter().zip(&imp_vars).zip(&imp_is_float) {
            env_body.insert(
                imp.name.clone(),
                Binding::Val {
                    var: pv.clone(),
                    is_float: is_flt,
                },
            );
        }
        for (idx, (an, pv)) in arg_names.iter().zip(pvars.iter()).enumerate() {
            if an != "_" {
                env_body.insert(
                    an.clone(),
                    Binding::Val {
                        var: pv.clone(),
                        is_float: sig.param_is_float.get(idx).copied().unwrap_or(false),
                    },
                );
            }
        }
        env_body.insert(
            head.to_owned(),
            Binding::LocalFn {
                sym: sym.clone(),
                caps: Vec::new(),
                arity,
                ret_float: sig.ret_is_float,
                returns_io,
            },
        );
        let prev_g = self.in_grammar;
        self.in_grammar = sig.is_grammar;
        let before = self.emitted();
        let tmp_body = self
            .lower_type_expr_in(rhs_te, &env_body, &inner_scope, body_mode)?
            .expr;
        let mut bound: BTreeSet<String> = pvars.iter().cloned().collect();
        bound.extend(imp_vars.iter().cloned());
        let mut fvs = BTreeSet::new();
        collect_free_vars(&tmp_body, &bound, &mut fvs);
        let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();
        let final_body = if caps.is_empty() {
            tmp_body
        } else {
            self.discard_since(before);
            env_body.insert(
                head.to_owned(),
                Binding::LocalFn {
                    sym: sym.clone(),
                    caps: caps.clone(),
                    arity,
                    ret_float: sig.ret_is_float,
                    returns_io,
                },
            );
            self.lower_type_expr_in(rhs_te, &env_body, &inner_scope, body_mode)?
                .expr
        };
        self.in_grammar = prev_g;
        let mut full_params = caps.clone();
        full_params.extend(imp_vars);
        full_params.extend(pvars);
        self.funcs
            .push(simple_fn(sym.clone(), false, full_params, final_body));
        let mut env_after = env.clone();
        env_after.insert(
            head.to_owned(),
            Binding::LocalFn {
                sym,
                caps,
                arity,
                ret_float: sig.ret_is_float,
                returns_io,
            },
        );
        Ok(env_after)
    }

    fn lower_cst_node(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_cst_node_in(node, env, scope, IoMode::Make)
    }

    fn lower_cst_node_in(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        match node.kind.as_str() {
            "TypeExpr" => self.lower_type_expr_in(node, env, scope, mode),
            "Expr" => self.lower_expr_in(node, env, scope, mode),
            "OpExpr" => self.lower_op_expr(node, env, scope, mode),
            "OpExprBase" => {
                let Some(tree) = split_op_expr_base(node, &self.fixities) else {
                    return Err(unsupported_expression(node));
                };
                self.lower_with_steps_mode(node, mode, |ctx, m| {
                    ctx.lower_op_tree(&tree, env, scope, m)
                })
            }
            "AppExpr" => self.lower_app_expr(node, env, scope, mode),
            "SimpleExpr" => self.lower_simple_expr_in(node, env, scope, mode),
            "SimplerExpr" => self.lower_simpler_expr(node, env, scope, mode),
            _ => Err(unsupported_expression(node)),
        }
    }

    fn lower_op_expr(
        &mut self,
        oe: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        if let Some(oeb) = oe.child_rule("OpExprBase") {
            let Some(tree) = split_op_expr_base(oeb, &self.fixities) else {
                return Err(unsupported_expression(oeb));
            };
            return self.lower_with_steps_mode(oeb, mode, |ctx, m| {
                ctx.lower_op_tree(&tree, env, scope, m)
            });
        }
        Err(unsupported_expression(form(oe)))
    }

    fn lower_op_tree(
        &mut self,
        tree: &OpTree<'_>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        match tree {
            OpTree::Atom(n) => self.lower_cst_node_in(n, env, scope, mode),
            OpTree::Prefix { node, op, .. } if op.collect_text().trim() != "-" => {
                Err(unsupported_expression(form(node)))
            }
            OpTree::Prefix { op, operand, .. } => {
                if let Some(c) = negative_literal(operand) {
                    return self.lower_constant(c, true);
                }
                let x = self.lower_op_tree(operand, env, scope, IoMode::Make)?;
                let x = self.operand_steps(operand, x);
                self.lower_sign(op, "negate", x)
            }
            OpTree::BinOp {
                op,
                op_node,
                lhs,
                rhs,
            } => {
                let [no_l, no_r] = self.operands_without_value(op_node, op, lhs, env);
                if mode == IoMode::Run && op == ">>=" && self.is_io_bind_op(op_node) {
                    let lhs_has_force = match &**lhs {
                        OpTree::Prefix { op: at, .. } | OpTree::BinOp { op_node: at, .. } => {
                            matches!(
                                self.decisions.implied(at),
                                Some(check::lazy::Implied::Force(_))
                            )
                        }
                        OpTree::Atom(_) => false,
                    };
                    let l = if no_l {
                        TypedExpr::scalar(unit()) // ADR 0307: an erased argument
                    } else if lhs_has_force {
                        let e = self.lower_op_tree(lhs, env, scope, IoMode::Make)?;
                        let e = self.operand_steps(lhs, e);
                        TypedExpr::scalar(self.run_action(e.expr))
                    } else {
                        self.lower_op_tree(lhs, env, scope, IoMode::Run)?
                    };
                    let r = if no_r {
                        TypedExpr::scalar(unit()) // ADR 0307: an erased argument
                    } else {
                        let e = self.lower_op_tree(rhs, env, scope, IoMode::Make)?;
                        self.operand_steps(rhs, e)
                    };
                    let v = self.fresh.fresh("_v");
                    let call = self.run_action(call_closure(r.expr, vec![var(&v)]));
                    return Ok(TypedExpr::scalar(let_in(v, l.expr, call)));
                }
                let mut operand = |tree: &OpTree<'_>, erased: bool| {
                    if erased {
                        return Ok(TypedExpr::scalar(unit())); // ADR 0307: an erased argument
                    }
                    let e = self.lower_op_tree(tree, env, scope, IoMode::Make)?;
                    Ok::<_, String>(self.operand_steps(tree, e))
                };
                let l = operand(lhs, no_l)?;
                let r = operand(rhs, no_r)?;
                self.combine_idr_op_in(l, op_node, op, r, env, scope, mode)
            }
        }
    }

    fn is_io_bind_op(&self, op_node: &CstNode) -> bool {
        matches!(
            self.decision(op_node),
            Some(check::Decision::Method {
                iface,
                dict: Dict::Instance { symbol, .. },
                ..
            }) if iface.rsplit('.').next() == Some("Monad") && symbol == "__bi_Monad_IO"
        )
    }

    /// `e`, the value of the operand `tree`, with the `Delay` or the `Force` of its place. The
    /// value of an atom has it already.
    fn operand_steps(&mut self, tree: &OpTree<'_>, e: TypedExpr) -> TypedExpr {
        let (OpTree::Prefix { op: at, .. } | OpTree::BinOp { op_node: at, .. }) = tree else {
            return e;
        };
        match self.decisions.implied(at) {
            Some(step) => self.step(at, step, e),
            None => e,
        }
    }

    fn lower_with_steps_mode(
        &mut self,
        n: &CstNode,
        mode: IoMode,
        f: impl FnOnce(&mut Self, IoMode) -> Result<TypedExpr, String>,
    ) -> Result<TypedExpr, String> {
        if std::ptr::eq(check::lazy::core(n), n)
            && let Some(step) = self.decisions.implied(n)
        {
            let inner = f(self, IoMode::Make)?;
            let stepped = self.step(n, step, inner);
            return Ok(match (step, mode) {
                (check::lazy::Implied::Force(_), IoMode::Run) => {
                    TypedExpr::scalar(self.run_action(stepped.expr))
                }
                _ => stepped,
            });
        }
        f(self, mode)
    }

    /// `e`, the value of `n`, with the `Delay` or the `Force` of its place (ADR 0298).
    fn with_steps(&mut self, n: &CstNode, e: TypedExpr) -> TypedExpr {
        match self.decisions.implied(n) {
            Some(step) if std::ptr::eq(check::lazy::core(n), n) => self.step(n, step, e),
            _ => e,
        }
    }

    fn step(&mut self, n: &CstNode, step: check::lazy::Implied, e: TypedExpr) -> TypedExpr {
        match step {
            check::lazy::Implied::Delay => self.delay(e),
            check::lazy::Implied::Force(ty) => {
                let e = self.force(e);
                with_prim(ty, e)
            }
            check::lazy::Implied::Unknown(name) => {
                self.stop(n, &format!("cannot determine the type for `{name}`"))
            }
        }
    }

    fn delay(&mut self, e: TypedExpr) -> TypedExpr {
        lazy_value::register_thunk(&mut self.ctors);
        TypedExpr::scalar(lazy_value::delay(&mut self.fresh, LAZY_CYCLE, e.expr))
    }

    fn force(&mut self, e: TypedExpr) -> TypedExpr {
        lazy_value::register_thunk(&mut self.ctors);
        TypedExpr::scalar(lazy_value::force(&mut self.fresh, e.expr))
    }

    fn combine_idr_op(
        &mut self,
        l: TypedExpr,
        op_node: &CstNode,
        op: &str,
        r: TypedExpr,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let empty_env = BTreeMap::new();
        let empty_scope = BTreeSet::new();
        self.combine_idr_op_in(l, op_node, op, r, &empty_env, &empty_scope, mode)
    }

    #[allow(clippy::too_many_arguments)]
    fn combine_idr_op_in(
        &mut self,
        l: TypedExpr,
        op_node: &CstNode,
        op: &str,
        r: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        if let Some(res) = self.lower_decided_name(op_node, vec![l.clone(), r.clone()], mode) {
            return res;
        }
        let (operand, result) = self.decisions.operands(op_node);
        let (l, r) = if matches!(
            op,
            "+" | "-" | "*" | "/" | "++" | "==" | "/=" | "<" | "<=" | ">" | ">="
        ) {
            (with_prim(operand, l), with_prim(operand, r))
        } else {
            (l, r)
        };
        let chosen_cons = (op == "::")
            .then(|| {
                self.typed_ctors
                    .borrow()
                    .get(&op_node.span.start.offset)
                    .cloned()
            })
            .flatten();
        if let Some((sym, tag)) = chosen_cons {
            if sym == "Cons" && tag == TAG_CONS {
                return Ok(self.combine_builtin_idr_op(l, op, r, None));
            }
            let res = self.lower_idr_call_with_braces(
                op_node,
                Resolved::Ctor { sym, tag, arity: 2 },
                vec![l, r],
                &[],
                env,
                scope,
                mode,
            )?;
            return Ok(with_prim(result, res));
        }
        let is_str_append = op == "++" && (l.is_str || r.is_str);
        if !is_str_append
            && let Ok(resolved) = self.resolve(op_node, op, &BTreeMap::new())
            && matches!(resolved, Resolved::Ctor { .. } | Resolved::Fn { .. })
        {
            let res = self.lower_idr_call_with_braces(
                op_node,
                resolved,
                vec![l, r],
                &[],
                env,
                scope,
                mode,
            )?;
            return Ok(with_prim(result, res));
        }
        if op == "." {
            let x = self.fresh.fresh("_x");
            let (f, g) = (self.fresh.fresh("_f"), self.fresh.fresh("_g"));
            let inner = call_closure(var(&g), vec![var(&x)]);
            let body = call_closure(var(&f), vec![inner]);
            let scope = BTreeSet::from([f.clone(), g.clone()]);
            let composed = self.lift_closure(vec![x], body, &scope);
            return Ok(TypedExpr::scalar(let_in(
                &f,
                l.expr,
                let_in(&g, r.expr, composed),
            )));
        }
        if matches!(op, "=" | "~=~") {
            // The type of an equality, which has no value at run time.
            return Ok(TypedExpr::scalar(unit())); // ADR 0307: a type
        }
        let name = op.trim_matches('`');
        if name == "on" {
            let [f, g, x, y] = ["_f", "_g", "_x", "_y"].map(|n| self.fresh.fresh(n));
            let gx = call_closure(var(&g), vec![var(&x)]);
            let gy = call_closure(var(&g), vec![var(&y)]);
            let body = call_closure(var(&f), vec![gx, gy]);
            let scope = BTreeSet::from([f.clone(), g.clone()]);
            let fun = self.lift_closure(vec![x, y], body, &scope);
            return Ok(TypedExpr::scalar(let_in(
                &f,
                l.expr,
                let_in(&g, r.expr, fun),
            )));
        }
        if !BUILTIN_OPS.contains(&name) {
            return self.missing_name(op_node, name);
        }
        if name == "<|>" && !self.in_grammar {
            // The lowering is that of the parsers of `Text.Parser`.
            return Ok(self.stop(op_node, "unresolved name `<|>`"));
        }
        let ty = operand.or(if l.is_float || r.is_float {
            Some(check::Prim::Double)
        } else {
            (l.is_str || r.is_str).then_some(check::Prim::String)
        });
        if number::OPERATORS.contains(&name) {
            return self.lower_arithmetic(op_node, name, ty, l.expr, r.expr);
        }
        if name == "++" && ty.is_none() && self.decisions.is_list(op_node) {
            let append = self.ensure_rt_list_append();
            return Ok(TypedExpr::scalar(app(append, vec![l.expr, r.expr])));
        }
        if ty.is_none()
            && TYPED_OPS.contains(&name)
            && let Some(stop) = self.undecided(op_node, name)?
        {
            return Ok(stop);
        }
        let res = self.combine_builtin_idr_op(l, name, r, ty);
        if mode == IoMode::Run && name == "$" {
            return Ok(TypedExpr::scalar(self.run_action(res.expr)));
        }
        Ok(res)
    }

    /// What `name` at `n`, whose meaning depends on the type of its operand, becomes when that
    /// type gives it no lowering; `None` when the checker chose the primitive operation.
    fn undecided(&mut self, n: &CstNode, name: &str) -> Result<Option<TypedExpr>, String> {
        self.decisions
            .unsupported(n, name)
            .map(|message| self.refuse(n, &message))
            .transpose()
    }

    /// The error `message` about a type at `n`. A module in a namespace of the standard library
    /// compiles, and the program stops with the message where it runs `n`.
    fn refuse(&mut self, n: &CstNode, message: &str) -> Result<TypedExpr, String> {
        if is_stdlib_module(&self.module_path) {
            return Ok(self.stop(n, message));
        }
        Err(format!(
            "{}:{}: {message}",
            n.span.start.line, n.span.start.column
        ))
    }

    /// The expression that writes `message` with the place of `n` and stops the program
    /// (ADR 0259).
    fn stop(&mut self, n: &CstNode, message: &str) -> TypedExpr {
        let message = format!(
            "{}: {}:{}: {message}",
            self.module_path.0.join("."),
            n.span.start.line,
            n.span.start.column
        );
        TypedExpr::scalar(mimoid_lang_common::ir::unsupported(
            &mut self.fresh,
            &message,
        ))
    }

    /// The name `raw` at `n`, which resolves to nothing that has a lowering. A name of the
    /// standard library, and any name in a module of its namespaces, stops the program where it
    /// runs (ADR 0307): the name may be right, and only its implementation is missing.
    fn missing_name(&mut self, n: &CstNode, raw: &str) -> Result<TypedExpr, String> {
        let message = format!("unresolved name `{raw}`");
        if self.is_standard_name(n, raw) {
            return Ok(self.stop(n, &message));
        }
        Err(format!(
            "{}:{}: {message}",
            n.span.start.line, n.span.start.column
        ))
    }

    /// An implementation that the constructor `nm` takes and the checker did not find.
    fn missing_dict(&mut self, nm: &CstNode) -> Result<TypedExpr, String> {
        let name = clean_idr_name(nm);
        self.refuse(
            nm,
            &format!("cannot find the implementation that `{name}` takes"),
        )
    }

    fn is_standard_name(&self, n: &CstNode, raw: &str) -> bool {
        let written = n.collect_text();
        is_stdlib_module(&self.module_path)
            || UNIMPLEMENTED.contains(&raw)
            || STANDARD_HANDLES.contains(&raw)
            || raw.starts_with("prim__")
            || split_qualified(written.trim()).is_some_and(|(q, _)| {
                self.imports.stdlib_qualifiers.contains(q)
                    || is_stdlib_module(&ModulePath::from_dotted(q))
            })
    }

    /// The function `f` of `arity` arguments whose body `body` gives, as a value.
    fn builtin_value(
        &mut self,
        arity: usize,
        body: impl FnOnce(&mut Self, Vec<TypedExpr>) -> Result<TypedExpr, String>,
    ) -> Result<TypedExpr, String> {
        let params: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_x")).collect();
        let args = params.iter().map(|p| TypedExpr::scalar(var(p))).collect();
        let body = body(self, args)?.expr;
        let f = self.lift_closure(params, body, &BTreeSet::new());
        Ok(TypedExpr::scalar(f))
    }

    fn combine_builtin_idr_op(
        &mut self,
        l: TypedExpr,
        op: &str,
        r: TypedExpr,
        ty: Option<check::Prim>,
    ) -> TypedExpr {
        match op {
            "$" | "<$>" => TypedExpr::scalar(call_closure(l.expr, vec![r.expr])),
            "<|>" => {
                // Parser alternation: \toks => case p(toks) of Right res => Right res; Left _ => q(toks)
                let alt_fn = self.ensure_rt_alt();
                TypedExpr::scalar(app(alt_fn, vec![l.expr, r.expr]))
            }
            "::" => TypedExpr::scalar(make_con(TAG_CONS, "Cons", vec![l.expr, r.expr])),
            "<>>" => {
                let fish_fn = self.ensure_rt_fish();
                TypedExpr::scalar(app(fish_fn, vec![l.expr, r.expr]))
            }
            "&&" => TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false))),
            "||" => TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr)),
            "++" => TypedExpr::text(prim(PrimOp::Append, vec![l.expr, r.expr])),
            "==" | "/=" | "<" | "<=" | ">" | ">=" => {
                TypedExpr::scalar(self.compare(op, ty, l.expr, r.expr))
            }
            _ => unreachable!("every operator of `BUILTIN_OPS` has an arm"),
        }
    }

    fn lower_app_expr(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let core = check::lazy::core(ae);
        if !std::ptr::eq(core, ae) && self.decisions.implied(core).is_some() {
            return self.lower_app_expr_extra(ae, env, scope, Vec::new(), mode);
        }
        if std::ptr::eq(core, ae)
            && let Some(step) = self.decisions.implied(ae)
        {
            let inner = self.lower_app_expr_extra(ae, env, scope, Vec::new(), IoMode::Make)?;
            let e = with_prim(self.decisions.expr(ae), inner);
            let stepped = self.step(ae, step, e);
            return Ok(match (step, mode) {
                (check::lazy::Implied::Force(_), IoMode::Run) => {
                    TypedExpr::scalar(self.run_action(stepped.expr))
                }
                _ => stepped,
            });
        }
        let e = self.lower_app_expr_extra(ae, env, scope, Vec::new(), mode)?;
        Ok(with_prim(self.decisions.expr(ae), e))
    }

    /// An application with `extra` arguments appended (ADR 0057: a method defined with
    /// fewer arguments than its type).
    pub(super) fn lower_app_expr_extra(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        extra: Vec<TypedExpr>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        if !extra.is_empty() && ae.child_rule("SimpleExpr").is_none() {
            let f = self.lower_app_expr(ae, env, scope, IoMode::Make)?;
            let call = call_closure(f.expr, extra.into_iter().map(|a| a.expr).collect());
            return Ok(TypedExpr::scalar(if mode == IoMode::Run {
                self.run_action(call)
            } else {
                call
            }));
        }
        if let Some(c) = ae.child_rule("Case") {
            return self.lower_case(c, env, scope, mode);
        }
        if let Some(db) = ae.child_rule("DoBlock") {
            return self.lower_do_block(db, env, scope, mode);
        }
        if let Some(lam) = ae.child_rule("Lam") {
            return self.lower_lam(lam, env, scope);
        }
        if let Some(ife) = ae.child_rule("If") {
            return self.lower_if(ife, env, scope, mode);
        }
        if let Some(tree) = negated(ae).and_then(|n| split_prefix(ae, n, &self.fixities)) {
            return self.lower_op_tree(&tree, env, scope, mode);
        }
        if let Some(le) = ae.child_rule("LazyExpr") {
            let word = lazy_word(le);
            if matches!(word, "Lazy" | "Inf") {
                // A type, which has no value at run time.
                return Ok(TypedExpr::scalar(unit())); // ADR 0307: a type
            }
            let e = le
                .child_rule("SimpleExpr")
                .ok_or(unsupported_expression(le))?;
            let e = self.lower_simple_expr(e, env, scope)?;
            return Ok(match word {
                "Delay" => self.delay(e),
                _ => {
                    let forced = self.force(e);
                    if mode == IoMode::Run {
                        TypedExpr::scalar(self.run_action(forced.expr))
                    } else {
                        forced
                    }
                }
            });
        }

        let Some(se) = ae.child_rule("SimpleExpr") else {
            return Err(unsupported_expression(form(ae)));
        };
        if !with::bars(ae).is_empty() {
            let head = tables::simple_name(se).map(clean_idr_name);
            let call = self.lower_with_call(ae, head, env, scope, mode)?;
            return Ok(if extra.is_empty() {
                call
            } else {
                let extra = extra.into_iter().map(|a| a.expr).collect();
                let c = call_closure(call.expr, extra);
                TypedExpr::scalar(if mode == IoMode::Run {
                    self.run_action(c)
                } else {
                    c
                })
            });
        }
        let arg_nodes = ae.child_rules("ArgExpr");
        for an in &arg_nodes {
            if an.child_rule("SimpleExpr").is_none() && an.child_rule("BraceArgs").is_none() {
                return Err(unsupported_expression(an));
            }
        }
        if arg_nodes.is_empty() && extra.is_empty() {
            return self.lower_simple_expr_in(se, env, scope, mode);
        }
        // A lazy function.
        if self.decisions.implied(check::lazy::core(se)).is_some() {
            let f = self.lower_simple_expr(se, env, scope)?;
            let mut args = Vec::new();
            for an in &arg_nodes {
                if let Some(ase) = an.child_rule("SimpleExpr") {
                    args.push(self.lower_simple_expr(ase, env, scope)?.expr);
                }
            }
            args.extend(extra.into_iter().map(|a| a.expr));
            let call = call_closure(f.expr, args);
            return Ok(TypedExpr::scalar(if mode == IoMode::Run {
                self.run_action(call)
            } else {
                call
            }));
        }
        // `{ f := v } r` (ADR 0057).
        if se.child_rule("PostfixProj").is_none()
            && let Some(rec) = se
                .child_rule("SimplerExpr")
                .and_then(|s| s.child_rule("Record"))
        {
            let mut vals = Vec::new();
            for an in &arg_nodes {
                if let Some(ase) = an.child_rule("SimpleExpr") {
                    vals.push(self.lower_simple_expr(ase, env, scope)?);
                }
            }
            vals.extend(extra);
            let mut it = vals.into_iter();
            let Some(target) = it.next() else {
                return Err(unsupported_expression(rec));
            };
            let updated = self.lower_update(rec, target.expr, env, scope)?;
            let rest: Vec<FrontendExpr> = it.map(|a| a.expr).collect();
            let expr = if rest.is_empty() {
                updated
            } else {
                call_closure(updated, rest)
            };
            return Ok(TypedExpr::scalar(if mode == IoMode::Run {
                self.run_action(expr)
            } else {
                expr
            }));
        }
        // A projection, method, or postfix function that the type checker decided (ADR 0057, 0084).
        if let Some(nm) = se
            .child_rule("SimplerExpr")
            .and_then(|sre| sre.child_rule("Atom"))
            .and_then(|a| a.child_rule("Name"))
            .filter(|_| se.child_rule("PostfixProj").is_none())
            && self.decision(nm).is_some_and(|d| {
                matches!(
                    d,
                    check::Decision::Field { .. }
                        | check::Decision::Method { .. }
                        | check::Decision::PostfixFn { .. }
                )
            })
        {
            let mask: Vec<bool> =
                if let Some(check::Decision::Method { iface, index, .. }) = self.decision(nm) {
                    self.tables
                        .ifaces
                        .get(&iface)
                        .and_then(|i| i.iface.methods.get(index))
                        .map(|(_, ty)| {
                            erased::explicit(ty)
                                .into_iter()
                                .map(|k| k.is_some())
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
            let mut brace_nodes = Vec::new();
            let mut args = Vec::new();
            for an in &arg_nodes {
                if let Some(ase) = an.child_rule("SimpleExpr") {
                    if mask.get(args.len()).copied().unwrap_or(false) {
                        args.push(TypedExpr::scalar(unit())); // ADR 0307: an erased argument
                    } else {
                        args.push(self.lower_simple_expr(ase, env, scope)?);
                    }
                } else if an.child_rule("BraceArgs").is_some() {
                    brace_nodes.push(*an);
                }
            }
            args.extend(extra.iter().cloned());
            if let Some(r) =
                self.lower_decided_name_with_braces(nm, args, &brace_nodes, env, scope, mode)
            {
                return r;
            }
        }

        let head = match se
            .child_rule("SimplerExpr")
            .and_then(|sre| sre.child_rule("Atom"))
            .and_then(|a| a.child_rule("Name"))
        {
            Some(nm) if se.child_rule("PostfixProj").is_none() => {
                Some((nm, self.resolve(nm, &clean_idr_name(nm), env)?))
            }
            _ => None,
        };
        if let Some((_, Resolved::Builtin(ref raw))) = head
            && raw == "unsafePerformIO"
            && extra.is_empty()
        {
            let ses: Vec<&CstNode> = arg_nodes
                .iter()
                .filter_map(|an| an.child_rule("SimpleExpr"))
                .collect();
            if !ses.is_empty() {
                let first = self.lower_simple_expr_in(ses[0], env, scope, IoMode::Run)?;
                if ses.len() == 1 {
                    return Ok(TypedExpr::scalar(first.expr));
                }
                let mut rest = Vec::with_capacity(ses.len() - 1);
                for s in &ses[1..] {
                    rest.push(self.lower_simple_expr(s, env, scope)?.expr);
                }
                let call = call_closure(first.expr, rest);
                return Ok(TypedExpr::scalar(if mode == IoMode::Run {
                    self.run_action(call)
                } else {
                    call
                }));
            }
        }
        if let Some((_, Resolved::Builtin(ref raw))) = head
            && raw == "the"
            && extra.is_empty()
        {
            let ses: Vec<&CstNode> = arg_nodes
                .iter()
                .filter_map(|an| an.child_rule("SimpleExpr"))
                .collect();
            if ses.len() == 2 {
                return self.lower_simple_expr_in(ses[1], env, scope, mode);
            }
        }
        if let Some((nm, Resolved::Ctor { ref sym, tag, .. })) = head
            && let Some(rname) = self.tables.record_ctors.get(sym).cloned()
            && let Some(r) = self.tables.records.get(&rname).cloned()
        {
            let tables::CtorArgs {
                slots,
                extra: extra_nodes,
                missing,
                ..
            } = tables::map_record_ctor_args(&r, &arg_nodes)?;
            let mut missing = missing.into_iter().peekable();
            let mut auto_dicts = self.decided_dicts(nm).into_iter();
            let mut slot_exprs = Vec::with_capacity(r.fields.len());
            let mut missing_params = Vec::new();
            let mut s2 = scope.clone();
            for (i, slot) in slots.into_iter().enumerate() {
                while missing.next_if(|&before| before <= i).is_some() {
                    missing_params.push(self.fresh.fresh("_erased"));
                }
                match slot {
                    Some(tables::RecArg::Expr(e)) => {
                        slot_exprs.push(self.lower_cst_node(e, env, scope)?.expr);
                    }
                    Some(tables::RecArg::Shorthand(sna)) => {
                        let fname = clean_idr_name(sna);
                        let res = self.resolve(sna, &fname, env)?;
                        slot_exprs.push(match res {
                            Resolved::Local(b) => {
                                let value = self.eval_binding(sna, &b)?;
                                self.with_steps(sna, value).expr
                            }
                            _ => return Err(unresolved_name(sna)),
                        });
                    }
                    Some(tables::RecArg::Dict(de)) => {
                        if r.field_metas[i].auto
                            && tables::ty_to_constraint(&r.fields[i].1, &self.tables).is_some()
                        {
                            let is_local_var = tables::simple_name(de)
                                .or_else(|| (de.kind == "Name").then_some(de))
                                .map(clean_idr_name)
                                .or_else(|| {
                                    let txt = de.collect_text();
                                    let tr = txt.trim();
                                    (!tr.is_empty() && !tr.contains(' ')).then(|| tr.to_owned())
                                })
                                .is_some_and(|n| {
                                    matches!(env.get(&n), Some(b) if !matches!(b, Binding::Erased(_)))
                                });
                            if is_local_var {
                                slot_exprs.push(self.lower_cst_node(de, env, scope)?.expr);
                            } else {
                                slot_exprs.push(match auto_dicts.next() {
                                    Some(d) => d,
                                    None => self.missing_dict(nm)?.expr,
                                });
                            }
                        } else {
                            slot_exprs.push(self.lower_cst_node(de, env, scope)?.expr);
                        }
                    }
                    None => {
                        if r.field_metas[i].auto {
                            if tables::ty_to_constraint(&r.fields[i].1, &self.tables).is_some() {
                                slot_exprs.push(match auto_dicts.next() {
                                    Some(d) => d,
                                    None => self.missing_dict(nm)?.expr,
                                });
                            } else if let Some(hv) = self
                                .decisions
                                .call_implicits
                                .get(&(nm.span.start.offset, i))
                                .cloned()
                            {
                                slot_exprs.push(self.lower_hole_value(nm, &hv, env)?.expr);
                            } else {
                                slot_exprs.push(self.omitted_field(nm, &r, i)?.expr);
                            }
                        } else if r.field_metas[i].implicit {
                            if let Some(hv) = self
                                .decisions
                                .call_implicits
                                .get(&(nm.span.start.offset, i))
                                .cloned()
                            {
                                slot_exprs.push(self.lower_hole_value(nm, &hv, env)?.expr);
                            } else {
                                slot_exprs.push(self.omitted_field(nm, &r, i)?.expr);
                            }
                        } else {
                            let pv = self.fresh.fresh(&format!("_rp{i}"));
                            s2.insert(pv.clone());
                            missing_params.push(pv.clone());
                            slot_exprs.push(var(pv));
                        }
                    }
                }
            }
            missing_params.extend(missing.map(|_| self.fresh.fresh("_erased")));
            let con = make_con(tag, sym.clone(), slot_exprs);
            if !missing_params.is_empty() {
                return Ok(TypedExpr::scalar(self.lift_closure(
                    missing_params,
                    con,
                    scope,
                )));
            }
            let mut rest = Vec::with_capacity(extra_nodes.len() + extra.len());
            for en in extra_nodes {
                rest.push(self.lower_cst_node(en, env, scope)?.expr);
            }
            rest.extend(extra.into_iter().map(|a| a.expr));
            return Ok(TypedExpr::scalar(if rest.is_empty() {
                con
            } else {
                call_closure(con, rest)
            }));
        }
        // Erased arguments of a function are not lowered (ADR 0057).
        let mask = match &head {
            Some((nm, f)) => self.arguments_without_value(nm, f),
            None => Vec::new(),
        };
        // A function of the same `parameters` block takes the block parameters first
        // (ADR 0062).
        let mut args = match &head {
            Some((nm, Resolved::Fn { sym, .. })) => {
                let sym = sym.clone();
                self.block_prefix_args(nm, &sym, env)?
            }
            _ => Vec::new(),
        };
        let given = arg_nodes.len();
        let mut brace_nodes: Vec<&CstNode> = Vec::new();
        for an in arg_nodes {
            if let Some(ase) = an.child_rule("SimpleExpr") {
                if mask.get(args.len()).copied().unwrap_or(false) {
                    args.push(TypedExpr::scalar(unit())); // ADR 0307: an erased argument
                } else {
                    match self.lower_simple_expr(ase, env, scope) {
                        Ok(arg) => args.push(arg),
                        Err(error) => {
                            return self.call_without_argument(head.as_ref(), given, error);
                        }
                    }
                }
            } else if an.child_rule("BraceArgs").is_some() {
                brace_nodes.push(an);
                continue;
            }
        }
        args.extend(extra);

        if let Some((nm, resolved)) = head {
            return self.lower_idr_call_with_braces(
                nm,
                resolved,
                args,
                &brace_nodes,
                env,
                scope,
                mode,
            );
        }
        let callee = self.lower_simple_expr(se, env, scope)?;
        let call = call_closure(callee.expr, args.into_iter().map(|a| a.expr).collect());
        Ok(TypedExpr::scalar(if mode == IoMode::Run {
            self.run_action(call)
        } else {
            call
        }))
    }

    /// `body(arr, pos)` when `pos` is an index of `arr`, else `outside`.
    fn in_array(
        &mut self,
        arr: &TypedExpr,
        pos: &TypedExpr,
        outside: FrontendExpr,
        body: impl FnOnce(FrontendExpr, FrontendExpr) -> FrontendExpr,
    ) -> FrontendExpr {
        let (a, p) = (self.fresh.fresh("_arr"), self.fresh.fresh("_pos"));
        let below_end = prim(
            PrimOp::Lt,
            vec![var(&p), prim(PrimOp::ArrayLen, vec![var(&a)])],
        );
        let inside = if_else(
            prim(PrimOp::Lt, vec![var(&p), int(0)]),
            bool_lit(false),
            below_end,
        );
        let checked = if_else(inside, body(var(&a), var(&p)), outside);
        let_in(&a, arr.expr.clone(), let_in(&p, pos.expr.clone(), checked))
    }

    /// A call of a builtin the lowering matches by name, or `None` if `raw` is not one or
    /// its arguments do not fit.
    fn lower_builtin_call(&mut self, raw: &str, args: Vec<TypedExpr>) -> Option<TypedExpr> {
        self.lower_builtin_call_mode(raw, args, IoMode::Make)
    }

    fn lower_builtin_call_mode(
        &mut self,
        raw: &str,
        args: Vec<TypedExpr>,
        mode: IoMode,
    ) -> Option<TypedExpr> {
        if raw == "unsafePerformIO" && !args.is_empty() {
            return Some(TypedExpr::scalar(
                self.run_action(args.into_iter().next().unwrap().expr),
            ));
        }
        if !(raw == "pure" && self.in_grammar) && is_io_builtin(raw) {
            return match mode {
                IoMode::Run => self.lower_builtin_call_run(raw, args),
                IoMode::Make => {
                    let vars: Vec<String> = (0..args.len())
                        .map(|i| self.fresh.fresh(&format!("_ba{i}")))
                        .collect();
                    let bound: Vec<TypedExpr> = args
                        .iter()
                        .zip(&vars)
                        .map(|(a, v)| TypedExpr {
                            expr: var(v),
                            ..a.clone()
                        })
                        .collect();
                    let body = self.lower_builtin_call_run(raw, bound)?;
                    let io = self.fresh.fresh("_io");
                    let scope: BTreeSet<String> = vars.iter().cloned().collect();
                    let mut expr = self.lift_closure(vec![io], body.expr, &scope);
                    for (v, a) in vars.into_iter().zip(args).rev() {
                        expr = let_in(v, a.expr, expr);
                    }
                    Some(TypedExpr::scalar(expr))
                }
            };
        }
        self.lower_builtin_call_run(raw, args)
    }

    fn lower_builtin_call_run(&mut self, raw: &str, args: Vec<TypedExpr>) -> Option<TypedExpr> {
        match raw {
            "primIO" | "fromPrim" if !args.is_empty() => {
                let f = args.into_iter().next().unwrap().expr;
                let res = self.run_action(f);
                let tag = self.ctors.get_or_register("MkIORes", 2);
                let val = self.fresh.fresh("_res");
                let w = self.fresh.fresh("_w");
                let alt = mimoid::frontend_ir::FrontendAlt {
                    tag,
                    ctor_name: "MkIORes".to_owned(),
                    bindings: vec![val.clone(), w],
                    body: var(&val),
                };
                return Some(TypedExpr::scalar(case_expr(res, vec![alt], None)));
            }
            "putStrLn" if !args.is_empty() => {
                return Some(TypedExpr::scalar(rt_println(
                    args.into_iter().next().unwrap().expr,
                    &mut self.fresh,
                )));
            }
            "putStr" if !args.is_empty() => {
                return Some(TypedExpr::scalar(mimoid_lang_common::ir::rt_putstr(
                    args.into_iter().next().unwrap().expr,
                )));
            }
            "printLn" | "print" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                let s = self.show_untyped(a);
                if raw == "print" {
                    return Some(TypedExpr::scalar(mimoid_lang_common::ir::rt_putstr(s)));
                }
                return Some(TypedExpr::scalar(rt_println(s, &mut self.fresh)));
            }
            "show" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                return Some(TypedExpr::text(self.show_untyped(a)));
            }
            "sqrt" | "prim__doubleSqrt" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                return Some(TypedExpr::float(prim(PrimOp::FSqrt, vec![a.expr])));
            }
            "floor" | "prim__doubleFloor" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                return Some(TypedExpr::float(self.double_round_toward(a.expr, false)));
            }
            "ceiling" | "prim__doubleCeiling" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                return Some(TypedExpr::float(self.double_round_toward(a.expr, true)));
            }
            "pow" | "prim__doublePow" if args.len() >= 2 => {
                let mut it = args.into_iter();
                let x = it.next().unwrap();
                let y = it.next().unwrap();
                return Some(TypedExpr::float(self.double_pow(x.expr, y.expr)));
            }
            "not" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                return Some(TypedExpr::scalar(if_else(
                    a.expr,
                    bool_lit(false),
                    bool_lit(true),
                )));
            }
            "showParens" if args.len() >= 2 => {
                let [is_wrapped, s] = [0, 1].map(|i| args[i].expr.clone());
                let text = self.fresh.fresh("_s");
                let open = prim(PrimOp::Append, vec![str_lit("("), var(&text)]);
                let wrapped = prim(PrimOp::Append, vec![open, str_lit(")")]);
                let value = if_else(is_wrapped, wrapped, var(&text));
                return Some(TypedExpr::text(let_in(&text, s, value)));
            }
            "showCon" if args.len() == 3 => {
                let mut it = args.into_iter().map(|a| a.expr);
                let [prec, con, rest] = [(); 3].map(|_| it.next().expect("three args"));
                let inner = self.fresh.fresh("_s");
                let text = prim(PrimOp::Append, vec![con, rest]);
                let wrapped = prim(
                    PrimOp::Append,
                    vec![
                        prim(PrimOp::Append, vec![str_lit("("), var(&inner)]),
                        str_lit(")"),
                    ],
                );
                let open_tag = self.ctors.get_or_register("Open", 0);
                let equal_tag = self.ctors.get_or_register("Equal", 0);
                let alt = |tag, name: &str| mimoid::frontend_ir::FrontendAlt {
                    tag,
                    ctor_name: name.to_owned(),
                    bindings: Vec::new(),
                    body: var(&inner),
                };
                let body = case_expr(
                    prec,
                    vec![alt(open_tag, "Open"), alt(equal_tag, "Equal")],
                    Some(wrapped),
                );
                return Some(TypedExpr::text(let_in(&inner, text, body)));
            }
            "delay" if !args.is_empty() => {
                // The argument is computed before the call.
                let x = self.fresh.fresh("_x");
                let value = args.into_iter().next().unwrap().expr;
                let delayed = self.delay(TypedExpr::scalar(var(&x))).expr;
                return Some(TypedExpr::scalar(let_in(x, value, delayed)));
            }
            "force" if !args.is_empty() => {
                return Some(self.force(args.into_iter().next().unwrap()));
            }
            "the" if args.len() >= 2 => {
                return Some(args.into_iter().nth(1).unwrap());
            }
            "pure" if !args.is_empty() => {
                let val = args.into_iter().next().unwrap();
                if self.in_grammar {
                    let st_v = self.fresh.fresh("_st");
                    let body = make_con(
                        TAG_RIGHT,
                        "Right",
                        vec![make_con(TAG_TUPLE2, "_Tuple2", vec![val.expr, var(&st_v)])],
                    );
                    return Some(TypedExpr::scalar(self.lift_closure(
                        vec![st_v],
                        body,
                        &BTreeSet::new(),
                    )));
                }
                return Some(val);
            }
            "isSpace" if !args.is_empty() => {
                let c = args.into_iter().next().unwrap().expr;
                let cv = self.fresh.fresh("_ch");
                return Some(TypedExpr::scalar(let_in(
                    &cv,
                    c,
                    if_else(
                        prim(PrimOp::Eq, vec![var(&cv), int(32)]),
                        bool_lit(true),
                        if_else(
                            prim(PrimOp::Eq, vec![var(&cv), int(9)]),
                            bool_lit(true),
                            if_else(
                                prim(PrimOp::Eq, vec![var(&cv), int(10)]),
                                bool_lit(true),
                                prim(PrimOp::Eq, vec![var(&cv), int(13)]),
                            ),
                        ),
                    ),
                )));
            }
            "isDigit" if !args.is_empty() => {
                let c = args.into_iter().next().unwrap().expr;
                let cv = self.fresh.fresh("_dg");
                return Some(TypedExpr::scalar(let_in(
                    &cv,
                    c,
                    if_else(
                        prim(PrimOp::Ge, vec![var(&cv), int(48)]),
                        prim(PrimOp::Le, vec![var(&cv), int(57)]),
                        bool_lit(false),
                    ),
                )));
            }
            "integerToNat" if args.len() == 1 => {
                let n = self.fresh.fresh("_n");
                let e = args.into_iter().next().expect("one arg").expr;
                let neg = exact::cmp(&mut self.fresh, PrimOp::Lt, var(&n), exact::lit(0));
                return Some(TypedExpr::scalar(let_in(
                    &n,
                    e,
                    if_else(neg, exact::lit(0), var(&n)),
                )));
            }
            "finToNat" | "finToInteger" if args.len() == 1 => {
                let f = self.ensure_rt_fin_to_nat();
                return Some(TypedExpr::scalar(app(
                    f,
                    vec![args[0].expr.clone(), exact::lit(0)],
                )));
            }
            "map" if args.len() == 2 => {
                let mfn = self.ensure_rt_map();
                return Some(TypedExpr::scalar(app(
                    mfn,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                )));
            }
            "intersperse" if args.len() == 2 => {
                let ifn = self.ensure_rt_intersperse();
                return Some(TypedExpr::scalar(app(
                    ifn,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                )));
            }
            "on" if args.len() == 4 => {
                let g = self.fresh.fresh("_g");
                let mut it = args.into_iter().map(|a| a.expr);
                let [f, gv, x, y] = [(); 4].map(|_| it.next().expect("four args"));
                let gx = call_closure(var(&g), vec![x]);
                let gy = call_closure(var(&g), vec![y]);
                return Some(TypedExpr::scalar(let_in(
                    &g,
                    gv,
                    call_closure(f, vec![gx, gy]),
                )));
            }
            "insert" if args.len() == 3 => {
                let ifn = self.ensure_rt_sm_insert();
                return Some(TypedExpr::scalar(app(
                    ifn,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                )));
            }
            "foldl" if args.len() == 3 => {
                // Works for both SortedMap and List!
                let ffn = self.ensure_rt_foldl();
                return Some(TypedExpr::scalar(app(
                    ffn,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                )));
            }
            // As in `Data.IOArray`, the elements are `Maybe` values that start as `Nothing`.
            "newArray" if !args.is_empty() => {
                return Some(TypedExpr::scalar(prim(
                    PrimOp::ArrayNew,
                    vec![args[0].expr.clone(), nothing()],
                )));
            }
            "writeArray" if args.len() >= 3 => {
                let el = self.fresh.fresh("_el");
                let write = self.in_array(&args[0], &args[1], bool_lit(false), |arr, pos| {
                    let just = make_con(TAG_JUST, "Just", vec![var(&el)]);
                    let set = prim(PrimOp::ArraySet, vec![arr, pos, just]);
                    let_in("_", set, bool_lit(true))
                });
                return Some(TypedExpr::scalar(let_in(&el, args[2].expr.clone(), write)));
            }
            "readArray" if args.len() >= 2 => {
                let read = self.in_array(&args[0], &args[1], nothing(), |arr, pos| {
                    prim(PrimOp::ArrayGet, vec![arr, pos])
                });
                return Some(TypedExpr::scalar(read));
            }
            // The value of `Fin` and the like is that of the argument, and the functions
            // from an empty type are never called.
            "fromList" | "id" | "void" | "believe_me" | "weakenNeutral" | "uninhabited"
            | "absurd" | "absurdity" | "interpolate"
                if !args.is_empty() =>
            {
                return Some(args.into_iter().next().unwrap());
            }
            // The first two arguments are types.
            "prim__believe_me" if args.len() >= 3 => {
                return Some(args.into_iter().nth(2).unwrap());
            }
            "const" if args.len() >= 2 => {
                return Some(args.into_iter().next().unwrap());
            }
            "fst" | "snd" if !args.is_empty() => {
                let mut args = args.into_iter().map(|a| a.expr);
                let pair = args.next().expect("the call has an argument");
                let rest: Vec<FrontendExpr> = args.collect();
                let part = self.pair_part(raw == "fst", pair);
                return Some(TypedExpr::scalar(if rest.is_empty() {
                    part
                } else {
                    call_closure(part, rest)
                }));
            }
            // A value of an equality is `Refl`.
            "irrelevantEq" if !args.is_empty() => {
                let tag = self.ctors.get_or_register("Refl", 0);
                return Some(TypedExpr::scalar(make_con(tag, "Refl", Vec::new())));
            }
            "cong" if args.len() >= 2 => {
                return Some(args.into_iter().nth(1).unwrap());
            }
            "prim__add_Integer" | "prim__sub_Integer" | "prim__mul_Integer" if args.len() >= 2 => {
                let op = match raw {
                    "prim__add_Integer" => PrimOp::Add,
                    "prim__sub_Integer" => PrimOp::Sub,
                    _ => PrimOp::Mul,
                };
                let [x, y] = [0, 1].map(|i| args[i].expr.clone());
                return Some(TypedExpr::scalar(exact::ex(op, x, y)));
            }
            "minus" if args.len() == 2 => {
                let [x, y] = [0, 1].map(|i| args[i].expr.clone());
                return Some(TypedExpr::scalar(self.nat_minus(x, y)));
            }
            "prim__arraySet" if args.len() >= 3 => {
                return Some(TypedExpr::scalar(prim(
                    PrimOp::ArraySet,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                )));
            }
            "newBuffer" if !args.is_empty() => {
                return Some(TypedExpr::scalar(make_con(
                    TAG_JUST,
                    "Just",
                    vec![prim(PrimOp::BytesNew, vec![args[0].expr.clone()])],
                )));
            }
            "setBits8" if args.len() >= 3 => {
                return Some(TypedExpr::scalar(prim(
                    PrimOp::BytesSet,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                )));
            }
            "getBits8" if args.len() >= 2 => {
                return Some(TypedExpr::scalar(prim(
                    PrimOp::BytesGet,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                )));
            }
            "newIORef" if !args.is_empty() => {
                return Some(TypedExpr::scalar(prim(
                    PrimOp::RefNew,
                    vec![args[0].expr.clone()],
                )));
            }
            "readIORef" if !args.is_empty() => {
                return Some(TypedExpr::scalar(prim(
                    PrimOp::RefGet,
                    vec![args[0].expr.clone()],
                )));
            }
            "writeIORef" if args.len() >= 2 => {
                return Some(TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                )));
            }
            "modifyIORef" if args.len() >= 2 => {
                let rv = args[0].expr.clone();
                let new_v = call_closure(
                    args[1].expr.clone(),
                    vec![prim(PrimOp::RefGet, vec![rv.clone()])],
                );
                return Some(TypedExpr::scalar(prim(PrimOp::RefSet, vec![rv, new_v])));
            }
            "terminal" if args.len() >= 2 => {
                let tfn = self.ensure_rt_terminal();
                return Some(TypedExpr::scalar(app(tfn, vec![args[1].expr.clone()])));
            }
            "many" if !args.is_empty() => {
                let mfn = self.ensure_rt_many();
                return Some(TypedExpr::scalar(app(mfn, vec![args[0].expr.clone()])));
            }
            "parse" if args.len() >= 2 => {
                return Some(TypedExpr::scalar(call_closure(
                    args[0].expr.clone(),
                    vec![args[1].expr.clone()],
                )));
            }
            _ => {}
        }
        None
    }

    /// `length` at `nm`, of a `List` or of a `String` as the type of `arg` says.
    fn lower_length(&mut self, nm: &CstNode, arg: TypedExpr) -> Result<TypedExpr, String> {
        if self.decisions.is_list(nm) {
            let f = self.ensure_rt_length();
            return Ok(TypedExpr::scalar(exact::tag_fit(app(
                f,
                vec![arg.expr, int(0)],
            ))));
        }
        if self.decisions.operands(nm).0 != Some(check::Prim::String)
            && !arg.is_str
            && let Some(stop) = self.undecided(nm, "length")?
        {
            return Ok(stop);
        }
        Ok(TypedExpr::scalar(exact::tag_fit(self.count(arg.expr))))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_kept_fn_closure(
        &mut self,
        nm: &CstNode,
        kept_imps: &[implicits::ImplicitParam],
        all_imps: &[implicits::ImplicitParam],
        passed_imps: &[(usize, implicits::ImplicitParam)],
        fixed_prefix: Vec<FrontendExpr>,
        fn_ty: Option<&mimoid_lang_common::types::Ty>,
        braces: &[&CstNode],
        explicit_arity: usize,
        mask: Option<&[bool]>,
        direct_sym: Option<(&str, bool)>,
        closure_expr: Option<FrontendExpr>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let keep_from = all_imps.len().saturating_sub(kept_imps.len());
        let prefix_passed: Vec<(usize, implicits::ImplicitParam)> = passed_imps
            .iter()
            .filter(|(idx, _)| *idx < keep_from)
            .cloned()
            .collect();
        let (prefix_imp_exprs, lets) = self.lower_passed_implicits(
            nm,
            &prefix_passed,
            all_imps,
            fn_ty,
            braces,
            &mut [],
            env,
            scope,
        )?;
        let mut captures: Vec<(String, FrontendExpr)> = Vec::new();
        let mut cap_scope = BTreeSet::new();
        let mut capture = |fresh: &mut Fresh, pfx: &str, e: FrontendExpr| {
            let v = fresh.fresh(pfx);
            cap_scope.insert(v.clone());
            captures.push((v.clone(), e));
            var(&v)
        };
        let mut call_args: Vec<FrontendExpr> = Vec::new();
        for p in fixed_prefix {
            call_args.push(capture(&mut self.fresh, "_kfx", p));
        }
        let kept_vars: Vec<String> = (0..kept_imps.len())
            .map(|i| self.fresh.fresh(&format!("_ki{i}")))
            .collect();
        let mut pref_it = prefix_imp_exprs.into_iter();
        for (idx, _) in passed_imps {
            if *idx < keep_from {
                if let Some(e) = pref_it.next() {
                    call_args.push(capture(&mut self.fresh, "_kip", e));
                }
            } else {
                call_args.push(var(&kept_vars[*idx - keep_from]));
            }
        }
        let exp_vars: Vec<String> = (0..explicit_arity)
            .map(|i| self.fresh.fresh(&format!("_kp{i}")))
            .collect();
        for (i, pv) in exp_vars.iter().enumerate() {
            if !mask.is_some_and(|m| m.get(i).copied().unwrap_or(false)) {
                call_args.push(var(pv));
            }
        }
        let body = if let Some((sym, returns_io)) = direct_sym {
            if returns_io {
                self.wrap_io_call(sym, call_args)
            } else {
                app(sym.to_owned(), call_args)
            }
        } else {
            let fv = capture(
                &mut self.fresh,
                "_kfn",
                closure_expr.expect("direct_sym or closure_expr"),
            );
            call_closure(fv, call_args)
        };
        let mut params = kept_vars;
        params.extend(exp_vars);
        let lam = self.lift_closure(params, body, &cap_scope);
        let with_caps = captures
            .into_iter()
            .rev()
            .fold(lam, |acc, (v, rhs)| let_in(v, rhs, acc));
        let wrapped = lets
            .into_iter()
            .rev()
            .fold(with_caps, |acc, (v, rhs)| let_in(v, rhs, acc));
        Ok(TypedExpr::scalar(wrapped))
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_one_passed_implicit(
        &mut self,
        nm: &CstNode,
        imp_idx: usize,
        imp: &implicits::ImplicitParam,
        all_imps: &[implicits::ImplicitParam],
        named_braces: &[(String, Option<&CstNode>)],
        pos_brace: Option<&CstNode>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        def_env: &BTreeMap<String, Binding>,
        def_scope: &BTreeSet<String>,
        require: bool,
    ) -> Result<Option<TypedExpr>, String> {
        let call_key = nm.span.start.offset;
        if let Some((_, opt_te)) = named_braces.iter().find(|(n, _)| n == &imp.name) {
            return match opt_te {
                Some(te) => Ok(Some(self.lower_type_expr(te, env, scope)?)),
                None => match env.get(&imp.name) {
                    Some(b) => Ok(Some(self.eval_binding(nm, b)?)),
                    None => Err(unresolved_name(nm)),
                },
            };
        }
        if let Some(te) = pos_brace {
            return Ok(Some(self.lower_type_expr(te, env, scope)?));
        }
        if let Some(hv) = self
            .decisions
            .call_implicits
            .get(&(call_key, imp_idx))
            .cloned()
        {
            return Ok(Some(self.lower_hole_value(nm, &hv, env)?));
        }
        if let Some(shifted_te) = self
            .decisions
            .default_exprs
            .get(&(call_key, imp_idx))
            .cloned()
        {
            for name_node in shifted_te.find_all("Name") {
                let raw = clean_idr_name(name_node);
                if all_imps.iter().any(|p| p.name == raw) && !def_env.contains_key(&raw) {
                    return self.erased_value(nm, &raw, erased::Erased::VALUE).map(Some);
                }
            }
            return Ok(Some(self.lower_type_expr(
                &shifted_te,
                def_env,
                def_scope,
            )?));
        }
        if require {
            return self
                .erased_value(nm, &imp.name, erased::Erased::VALUE)
                .map(Some);
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_passed_implicits(
        &mut self,
        nm: &CstNode,
        passed_imps: &[(usize, implicits::ImplicitParam)],
        all_imps: &[implicits::ImplicitParam],
        fn_ty: Option<&mimoid_lang_common::types::Ty>,
        braces: &[&CstNode],
        explicit_args: &mut [TypedExpr],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<PassedImplicitsLowered, String> {
        if all_imps.is_empty() && passed_imps.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let (named_braces, pos_braces) = implicits::extract_brace_args(braces);
        let mut pos_map: BTreeMap<usize, &CstNode> = BTreeMap::new();
        let mut pos_it = pos_braces.iter().copied();
        for (i, p) in all_imps.iter().enumerate() {
            if p.kind == implicits::ImplicitKind::Auto
                && !named_braces.iter().any(|(n, _)| n == &p.name)
                && let Some(te) = pos_it.next()
            {
                pos_map.insert(i, te);
            }
        }
        let call_key = nm.span.start.offset;
        let has_default = passed_imps
            .iter()
            .any(|(idx, _)| self.decisions.default_exprs.contains_key(&(call_key, *idx)));

        if !has_default {
            let mut out = Vec::with_capacity(passed_imps.len());
            for (imp_idx, imp) in passed_imps {
                if let Some(v) = self.lower_one_passed_implicit(
                    nm,
                    *imp_idx,
                    imp,
                    all_imps,
                    &named_braces,
                    pos_map.get(imp_idx).copied(),
                    env,
                    scope,
                    env,
                    scope,
                    true,
                )? {
                    out.push(v.expr);
                }
            }
            return Ok((out, Vec::new()));
        }

        let slots = fn_ty
            .map(|ty| implicits::param_slots(ty, all_imps))
            .unwrap_or_else(|| {
                all_imps
                    .iter()
                    .enumerate()
                    .map(|(idx, param)| implicits::ParamSlot::Implicit {
                        idx,
                        param: param.clone(),
                    })
                    .collect()
            });
        let mut def_env = env.clone();
        let mut def_scope = scope.clone();
        let mut lets: Vec<(String, FrontendExpr)> = Vec::new();
        let mut out = Vec::with_capacity(passed_imps.len());
        let is_needed = |idx: usize| passed_imps.iter().any(|(i, _)| *i == idx);
        for (slot_pos, slot) in slots.iter().enumerate() {
            let has_later_default = slots[slot_pos + 1..].iter().any(|s| {
                matches!(s, implicits::ParamSlot::Implicit { idx, .. }
                    if is_needed(*idx) && self.decisions.default_exprs.contains_key(&(call_key, *idx)))
            });
            match slot {
                implicits::ParamSlot::Implicit { idx, param } => {
                    let needed_here = is_needed(*idx);
                    if !needed_here && !has_later_default {
                        continue;
                    }
                    if let Some(mut val) = self.lower_one_passed_implicit(
                        nm,
                        *idx,
                        param,
                        all_imps,
                        &named_braces,
                        pos_map.get(idx).copied(),
                        env,
                        scope,
                        &def_env,
                        &def_scope,
                        needed_here,
                    )? {
                        if has_later_default {
                            let tmp = self.fresh.fresh("_imp");
                            def_scope.insert(tmp.clone());
                            def_env.insert(
                                param.name.clone(),
                                Binding::Val {
                                    var: tmp.clone(),
                                    is_float: val.is_float,
                                },
                            );
                            lets.push((tmp.clone(), val.expr));
                            val.expr = var(tmp);
                        }
                        if needed_here {
                            out.push(val.expr);
                        }
                    }
                }
                implicits::ParamSlot::Explicit {
                    idx,
                    name: Some(n),
                    erased,
                    ..
                } if has_later_default && !*erased => {
                    if let Some(arg) = explicit_args.get_mut(*idx) {
                        let tmp = self.fresh.fresh("_arg");
                        def_scope.insert(tmp.clone());
                        def_env.insert(
                            n.clone(),
                            Binding::Val {
                                var: tmp.clone(),
                                is_float: arg.is_float,
                            },
                        );
                        let orig = std::mem::replace(&mut arg.expr, var(&tmp));
                        lets.push((tmp, orig));
                    }
                }
                _ => {}
            }
        }
        Ok((out, lets))
    }

    fn lower_idr_call(
        &mut self,
        nm: &CstNode,
        resolved: Resolved,
        args: Vec<TypedExpr>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let empty_env = BTreeMap::new();
        let empty_scope = BTreeSet::new();
        self.lower_idr_call_with_braces(nm, resolved, args, &[], &empty_env, &empty_scope, mode)
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_idr_call_with_braces(
        &mut self,
        nm: &CstNode,
        resolved: Resolved,
        mut args: Vec<TypedExpr>,
        braces: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        if let Resolved::Builtin(raw) = &resolved
            && let Some(arity) = plain_arity(raw)
        {
            if args.len() < arity {
                return self.lower_partial_builtin(nm, raw, args, arity);
            }
            if args.len() > arity {
                // The result of `id f x` is a function that takes the rest.
                let mut args = args;
                let rest = args.split_off(arity).into_iter().map(|a| a.expr).collect();
                let f = self.lower_idr_call(nm, resolved, args, IoMode::Make)?;
                let call = call_closure(f.expr, rest);
                return Ok(TypedExpr::scalar(if mode == IoMode::Run {
                    self.run_action(call)
                } else {
                    call
                }));
            }
        }
        match resolved {
            Resolved::Builtin(raw) if raw == "cast" && args.len() == 1 => {
                let (from, to) = self.decisions.operands(nm);
                let arg = args.into_iter().next().expect("the length is one");
                if (to.is_none() || (from.is_none() && !arg.is_float && !arg.is_str))
                    && let Some(stop) = self.undecided(nm, "cast")?
                {
                    return Ok(stop);
                }
                Ok(self.lower_cast(with_prim(from, arg), from, to))
            }
            Resolved::Builtin(raw)
                if matches!(raw.as_str(), "abs" | "negate") && args.len() == 1 =>
            {
                let arg = args.into_iter().next().expect("the length is one");
                self.lower_sign(nm, &raw, arg)
            }
            Resolved::Builtin(raw) if BUILTIN_OPS.contains(&raw.as_str()) && args.len() == 2 => {
                let mut args = args.into_iter();
                let mut arg = || args.next().expect("there are two");
                let (l, r) = (arg(), arg());
                self.combine_idr_op_in(l, nm, &raw, r, env, scope, mode)
            }
            Resolved::Builtin(raw)
                if raw == "insert" && args.len() == 3 && !self.is_ordered_as_int(nm) =>
            {
                let message = self
                    .decisions
                    .unsupported(nm, "insert")
                    .unwrap_or_else(|| "`insert` is not supported".to_owned());
                self.refuse(nm, &message)
            }
            Resolved::Builtin(raw)
                if matches!(raw.as_str(), "show" | "print" | "printLn")
                    && args.first().is_some_and(|a| !a.is_float && !a.is_str) =>
            {
                if let Some(stop) = self.undecided(nm, &raw)? {
                    return Ok(stop);
                }
                match self.lower_builtin_call_mode(&raw, args, mode) {
                    Some(e) => Ok(e),
                    None => self.missing_name(nm, &raw),
                }
            }
            Resolved::Builtin(raw) if raw == "length" && args.len() == 1 => {
                let arg = args.into_iter().next().expect("the length is one");
                self.lower_length(nm, arg)
            }
            Resolved::Builtin(raw) if raw == "fastConcat" && args.len() == 1 => {
                let arg = args.into_iter().next().expect("the length is one");
                let cfn = self.ensure_rt_concat_str();
                Ok(TypedExpr::text(app(cfn, vec![arg.expr])))
            }
            Resolved::Builtin(raw) if raw == "concat" && args.len() == 1 => {
                let arg = args.into_iter().next().expect("the length is one");
                if self.decisions.operands(nm).1 == Some(check::Prim::String) {
                    let cfn = self.ensure_rt_concat_str();
                    Ok(TypedExpr::text(app(cfn, vec![arg.expr])))
                } else if self.decisions.is_result_list(nm) {
                    let cfn = self.ensure_rt_concat_list();
                    Ok(TypedExpr::scalar(app(cfn, vec![arg.expr])))
                } else if let Some(stop) = self.undecided(nm, "concat")? {
                    Ok(stop)
                } else {
                    self.refuse(nm, "`concat` is not supported for this type")
                }
            }
            Resolved::Builtin(raw) if text::arity(&raw) == Some(args.len()) => {
                self.text_call(nm, &raw, args)
            }
            Resolved::Builtin(raw) => match self.lower_builtin_call_mode(&raw, args, mode) {
                Some(e) => Ok(e),
                None => self.missing_name(nm, &raw),
            },
            Resolved::Local(Binding::LocalFn {
                sym,
                caps,
                arity,
                ret_float,
                returns_io,
            }) => {
                let (passed_imps, all_imps, fn_ty) = self
                    .local_passed_implicits
                    .get(&sym)
                    .cloned()
                    .unwrap_or_else(|| {
                        (
                            Vec::new(),
                            Vec::new(),
                            mimoid_lang_common::types::Ty::Undetermined,
                        )
                    });
                if args.is_empty()
                    && let Some(kept_imps) = self
                        .decisions
                        .kept_fn_implicits
                        .get(&nm.span.start.offset)
                        .cloned()
                {
                    let caps_exprs: Vec<FrontendExpr> = caps.iter().map(var).collect();
                    return self.lower_kept_fn_closure(
                        nm,
                        &kept_imps,
                        &all_imps,
                        &passed_imps,
                        caps_exprs,
                        (!all_imps.is_empty()).then_some(&fn_ty),
                        braces,
                        arity,
                        None,
                        Some((&sym, returns_io)),
                        None,
                        env,
                        scope,
                    );
                }
                let (imp_exprs, lets) = self.lower_passed_implicits(
                    nm,
                    &passed_imps,
                    &all_imps,
                    (!all_imps.is_empty()).then_some(&fn_ty),
                    braces,
                    &mut args,
                    env,
                    scope,
                )?;
                let mut full: Vec<FrontendExpr> = caps.iter().map(var).collect();
                let total_arity = imp_exprs.len() + arity;
                full.extend(imp_exprs);
                let a_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
                let wrap = |e: FrontendExpr| {
                    lets.into_iter()
                        .rev()
                        .fold(e, |body, (v, rhs)| let_in(v, rhs, body))
                };
                if a_exprs.len() < arity {
                    let rem = arity - a_exprs.len();
                    full.extend(a_exprs);
                    let pap = self.partial_app_io(&sym, full, Vec::new(), rem, returns_io);
                    return Ok(TypedExpr::scalar(wrap(pap)));
                }
                if a_exprs.len() > arity {
                    full.extend(a_exprs);
                    let rest = full.split_off(caps.len() + total_arity);
                    let call = call_closure(app(sym, full), rest);
                    let e = if mode == IoMode::Run {
                        self.run_action(call)
                    } else {
                        call
                    };
                    return Ok(TypedExpr::scalar(wrap(e)));
                }
                full.extend(a_exprs);
                if returns_io {
                    return Ok(match mode {
                        IoMode::Run => TypedExpr {
                            expr: wrap(app(sym, full)),
                            is_float: ret_float,
                            is_str: false,
                        },
                        IoMode::Make => TypedExpr::scalar(wrap(self.wrap_io_call(&sym, full))),
                    });
                }
                let call = app(sym, full);
                if mode == IoMode::Run {
                    Ok(TypedExpr::scalar(wrap(self.run_action(call))))
                } else {
                    Ok(TypedExpr {
                        expr: wrap(call),
                        is_float: ret_float,
                        is_str: false,
                    })
                }
            }
            Resolved::Local(Binding::Val { var: v, .. }) => {
                if args.is_empty()
                    && let Some(kept_imps) = self
                        .decisions
                        .kept_fn_implicits
                        .get(&nm.span.start.offset)
                        .cloned()
                {
                    let (all_imps, exp_ar) = self
                        .decisions
                        .local_val_implicits
                        .get(&nm.span.start.offset)
                        .cloned()
                        .unwrap_or_else(|| (kept_imps.clone(), 0));
                    let passed: Vec<(usize, implicits::ImplicitParam)> =
                        all_imps.iter().cloned().enumerate().collect();
                    return self.lower_kept_fn_closure(
                        nm,
                        &kept_imps,
                        &all_imps,
                        &passed,
                        Vec::new(),
                        None,
                        braces,
                        exp_ar,
                        None,
                        None,
                        Some(var(&v)),
                        env,
                        scope,
                    );
                }
                if let Some((imps, exp_ar)) = self
                    .decisions
                    .local_val_implicits
                    .get(&nm.span.start.offset)
                    .cloned()
                {
                    let passed: Vec<(usize, implicits::ImplicitParam)> =
                        imps.iter().cloned().enumerate().collect();
                    let (imp_exprs, lets) = self.lower_passed_implicits(
                        nm, &passed, &imps, None, braces, &mut args, env, scope,
                    )?;
                    let wrap = |e: FrontendExpr| {
                        lets.into_iter()
                            .rev()
                            .fold(e, |body, (vn, rhs)| let_in(vn, rhs, body))
                    };
                    if args.len() < exp_ar {
                        let mut all_given = imp_exprs;
                        all_given.extend(args.into_iter().map(|a| a.expr));
                        let rem = exp_ar - (all_given.len() - imps.len());
                        let mut cscope = BTreeSet::new();
                        let fv = self.fresh.fresh("_vf");
                        cscope.insert(fv.clone());
                        let mut cap_binds = Vec::with_capacity(all_given.len());
                        let mut cargs = Vec::with_capacity(all_given.len() + rem);
                        for ge in all_given {
                            let gv = self.fresh.fresh("_vg");
                            cscope.insert(gv.clone());
                            cargs.push(var(&gv));
                            cap_binds.push((gv, ge));
                        }
                        let ps: Vec<String> = (0..rem)
                            .map(|i| self.fresh.fresh(&format!("_vp{i}")))
                            .collect();
                        cargs.extend(ps.iter().map(var));
                        let lam = self.lift_closure(ps, call_closure(var(&fv), cargs), &cscope);
                        let mut out = let_in(fv, var(&v), lam);
                        for (gv, ge) in cap_binds.into_iter().rev() {
                            out = let_in(gv, ge, out);
                        }
                        return Ok(TypedExpr::scalar(wrap(out)));
                    }
                    let mut all_args = imp_exprs;
                    all_args.extend(args.into_iter().map(|a| a.expr));
                    let call = call_closure(var(v), all_args);
                    let expr = if mode == IoMode::Run {
                        self.run_action(call)
                    } else {
                        call
                    };
                    return Ok(TypedExpr::scalar(wrap(expr)));
                }
                let call = call_closure(var(v), args.into_iter().map(|a| a.expr).collect());
                Ok(TypedExpr::scalar(if mode == IoMode::Run {
                    self.run_action(call)
                } else {
                    call
                }))
            }
            Resolved::Local(Binding::Erased(e)) => self.erased_value(nm, &clean_idr_name(nm), e),
            Resolved::Ctor { sym, .. } if self.is_nat_ctor(&sym) => {
                let mut args = args.into_iter();
                let n = args.next().expect("a constructor call has an argument");
                Ok(TypedExpr::scalar(successor(n.expr)))
            }
            Resolved::Ctor { sym, tag, arity } => {
                let ctor_imps = if self.tables.record_ctors.contains_key(&sym) {
                    Vec::new()
                } else {
                    self.tables
                        .ctor_implicits
                        .get(&sym)
                        .cloned()
                        .unwrap_or_default()
                };
                let passed_imps: Vec<(usize, implicits::ImplicitParam)> =
                    ctor_imps.iter().cloned().enumerate().collect();
                let ctor_ty = self.tables.ctor_types.get(&sym).map(|f| f.ty.clone());
                let (imp_exprs, lets) = self.lower_passed_implicits(
                    nm,
                    &passed_imps,
                    &ctor_imps,
                    ctor_ty.as_ref(),
                    braces,
                    &mut args,
                    env,
                    scope,
                )?;
                let nimps = imp_exprs.len();
                if nimps > 0 {
                    self.ctors.get_or_register(&sym, nimps + arity);
                }
                let a_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
                let wrap = |e: FrontendExpr| {
                    lets.into_iter()
                        .rev()
                        .fold(e, |acc, (name, val)| let_in(name, val, acc))
                };
                if a_exprs.len() < arity {
                    let mut all_given = imp_exprs;
                    all_given.extend(a_exprs);
                    let given: Vec<String> = (0..all_given.len())
                        .map(|_| self.fresh.fresh("_g"))
                        .collect();
                    let rem = arity - (all_given.len() - nimps);
                    let ps: Vec<String> = (0..rem)
                        .map(|i| self.fresh.fresh(&format!("_ca{i}")))
                        .collect();
                    let mut fields: Vec<FrontendExpr> = given.iter().map(var).collect();
                    fields.extend(ps.iter().map(var));
                    let body = make_con(tag, sym, fields);
                    let f = self.lift_closure(ps, body, &given.iter().cloned().collect());
                    return Ok(TypedExpr::scalar(wrap(
                        given
                            .into_iter()
                            .zip(all_given)
                            .rev()
                            .fold(f, |f, (g, a)| let_in(g, a, f)),
                    )));
                }
                let mut fields = imp_exprs;
                fields.extend(a_exprs);
                Ok(TypedExpr::scalar(wrap(make_con(tag, sym, fields))))
            }
            Resolved::Fn {
                sym,
                arity,
                ret_float,
            } => {
                let returns_io = self.fn_returns_io(&sym);
                let mut a_exprs: Vec<FrontendExpr> = self.decided_dicts(nm);
                let ndicts = a_exprs.len();
                let passed_imps = self.tables.passed_implicits(&sym);
                let all_imps = self
                    .tables
                    .fn_implicits
                    .get(&sym)
                    .cloned()
                    .unwrap_or_default();
                let fn_ty = self.tables.fn_types.get(&sym).map(|f| f.ty.clone());
                if args.is_empty()
                    && let Some(kept_imps) = self
                        .decisions
                        .kept_fn_implicits
                        .get(&nm.span.start.offset)
                        .cloned()
                {
                    let mask = self.erasure_mask(&sym);
                    return self.lower_kept_fn_closure(
                        nm,
                        &kept_imps,
                        &all_imps,
                        &passed_imps,
                        a_exprs,
                        fn_ty.as_ref(),
                        braces,
                        arity,
                        mask.as_deref(),
                        Some((&sym, returns_io)),
                        None,
                        env,
                        scope,
                    );
                }
                let (imp_exprs, lets) = self.lower_passed_implicits(
                    nm,
                    &passed_imps,
                    &all_imps,
                    fn_ty.as_ref(),
                    braces,
                    &mut args,
                    env,
                    scope,
                )?;
                let nimps = imp_exprs.len();
                a_exprs.extend(imp_exprs);
                let arity = arity + ndicts + nimps;
                a_exprs.extend(args.into_iter().map(|a| a.expr));
                let wrap = |e: FrontendExpr| {
                    lets.into_iter()
                        .rev()
                        .fold(e, |body, (v, rhs)| let_in(v, rhs, body))
                };
                if let Some(mask) = self.erasure_mask(&sym)
                    && mask.contains(&true)
                {
                    let full: Vec<bool> = std::iter::repeat_n(false, ndicts + nimps)
                        .chain(mask)
                        .collect();
                    let call = self.masked_call_io(&sym, a_exprs, arity, &full, returns_io, mode);
                    return Ok(TypedExpr {
                        expr: wrap(call),
                        is_float: ret_float && (mode == IoMode::Run || !returns_io),
                        is_str: false,
                    });
                }
                if a_exprs.len() < arity {
                    let rem = arity - a_exprs.len();
                    let pap = self.partial_app_io(&sym, a_exprs, Vec::new(), rem, returns_io);
                    return Ok(TypedExpr::scalar(wrap(pap)));
                }
                if a_exprs.len() > arity {
                    let rest = a_exprs.split_off(arity);
                    let call = call_closure(app(sym, a_exprs), rest);
                    let e = if mode == IoMode::Run {
                        self.run_action(call)
                    } else {
                        call
                    };
                    return Ok(TypedExpr::scalar(wrap(e)));
                }
                if returns_io {
                    return Ok(match mode {
                        IoMode::Run => TypedExpr {
                            expr: wrap(app(sym, a_exprs)),
                            is_float: ret_float,
                            is_str: false,
                        },
                        IoMode::Make => TypedExpr::scalar(wrap(self.wrap_io_call(&sym, a_exprs))),
                    });
                }
                let call = app(sym, a_exprs);
                if mode == IoMode::Run {
                    Ok(TypedExpr::scalar(wrap(self.run_action(call))))
                } else {
                    Ok(TypedExpr {
                        expr: wrap(call),
                        is_float: ret_float,
                        is_str: false,
                    })
                }
            }
        }
    }

    /// The builtin `raw` of `arity` arguments applied to the fewer `args`: a function of the rest.
    fn lower_partial_builtin(
        &mut self,
        nm: &CstNode,
        raw: &str,
        args: Vec<TypedExpr>,
        arity: usize,
    ) -> Result<TypedExpr, String> {
        let given: Vec<String> = args.iter().map(|_| self.fresh.fresh("_g")).collect();
        let rest: Vec<String> = (args.len()..arity)
            .map(|_| self.fresh.fresh("_x"))
            .collect();
        let mut full: Vec<TypedExpr> = args
            .iter()
            .zip(&given)
            .map(|(a, g)| TypedExpr {
                expr: var(g),
                ..a.clone()
            })
            .collect();
        full.extend(rest.iter().map(|r| TypedExpr::scalar(var(r))));
        let body = self
            .lower_idr_call(nm, Resolved::Builtin(raw.to_owned()), full, IoMode::Make)?
            .expr;
        let f = self.lift_closure(rest, body, &given.iter().cloned().collect());
        Ok(TypedExpr::scalar(
            given
                .into_iter()
                .zip(args)
                .rev()
                .fold(f, |f, (g, a)| let_in(g, a.expr, f)),
        ))
    }

    fn lower_if(
        &mut self,
        ife: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let cond = self
            .lower_expr(ife.child_rule("Expr").unwrap(), env, scope)?
            .expr;
        let tes = ife.child_rules("TypeExpr");
        let t = self.lower_type_expr_in(tes[0], env, scope, mode)?;
        let e = self.lower_type_expr_in(tes[1], env, scope, mode)?;
        Ok(TypedExpr {
            expr: if_else(cond, t.expr, e.expr),
            is_float: t.is_float || e.is_float,
            is_str: t.is_str || e.is_str,
        })
    }

    fn lower_case(
        &mut self,
        c: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let scrut = self
            .lower_expr(c.child_rule("Expr").unwrap(), env, scope)?
            .expr;
        let sv = self.fresh.fresh("_c");
        let mut s2 = scope.clone();
        s2.insert(sv.clone());
        let alts = c.child_rule("Block").unwrap().find_all("CaseAlt");
        let body = self.lower_case_alts_in(&sv, &alts, env, &s2, mode)?;
        Ok(TypedExpr::scalar(let_in(sv, scrut, body)))
    }

    /// The arm of the alternative `alt` of a `case`, of a `let` or of a bind.
    fn case_arm(
        &mut self,
        alt: &CstNode,
        env: &BTreeMap<String, Binding>,
        out: &ArmOutput,
        mode: IoMode,
    ) -> Result<PatArm<'static>, String> {
        let pat = self.lower_pat_node(alt.child_rule("OpExpr").unwrap())?;
        let rhs_te = alt
            .child_rule("CaseRHS")
            .and_then(|r| r.child_rule("TypeExpr"))
            .cloned();
        let oe = env.clone();
        let arm_dicts = self
            .local_dicts
            .get(&alt.span.start.offset)
            .cloned()
            .unwrap_or_default();
        let mut sub = self.snapshot();
        let out = out.clone();

        Ok((
            pat,
            None,
            Box::new(move |p_env, p_scope, fr| {
                sub.fresh = fr.clone();
                let mut env2 = oe;
                for (k, v) in p_env {
                    erased::bind(&mut env2, k, v, false);
                }
                for dv in &arm_dicts {
                    if let Some(Binding::Val { var: bvar, .. }) = env2.get(dv) {
                        sub.dict_params.push(bvar.clone());
                    }
                }
                let e = rhs_te
                    .as_ref()
                    .map(|te| {
                        sub.lower_type_expr_in(te, &env2, p_scope, mode)
                            .map(|t| t.expr)
                            .unwrap_or_else(|err| {
                                out.err.borrow_mut().get_or_insert(err);
                                unit() // ADR 0307: the error is reported later
                            })
                    })
                    .unwrap_or_else(unit); // ADR 0307: `impossible`
                *fr = sub.fresh;
                out.funcs.borrow_mut().extend(sub.funcs);
                out.ctors.borrow_mut().push(sub.ctors);
                e
            }),
        ))
    }

    /// Keep what the lowered arms generated.
    fn take_arms(&mut self, out: &ArmOutput) -> Result<(), String> {
        if let Some(err) = out.err.borrow_mut().take() {
            return Err(err);
        }
        self.funcs.extend(out.funcs.borrow_mut().drain(..));
        for c in out.ctors.borrow_mut().drain(..) {
            self.merge_ctors(&c);
        }
        Ok(())
    }

    fn lower_case_alts(
        &mut self,
        sv: &str,
        alts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        self.lower_case_alts_in(sv, alts, env, scope, IoMode::Make)
    }

    fn lower_case_alts_in(
        &mut self,
        sv: &str,
        alts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        let out = ArmOutput::default();
        let mut arms: Vec<PatArm<'static>> = Vec::with_capacity(alts.len());
        for alt in alts {
            arms.push(self.case_arm(alt, env, &out, mode)?);
        }
        let empty = BTreeMap::new();
        let res = compile_pat_arms_or(sv, arms, match_fail(), &empty, scope, &mut self.fresh);
        self.take_arms(&out)?;
        Ok(res)
    }

    /// Bind `pat`, at `at`, to `rhs` in what `cont` lowers. `alts` are the alternatives for the
    /// values that `pat` does not take; each gives the result of the whole. A
    /// `let`, unlike `<-`, does not compute a value that nothing uses (ADR 0308).
    fn lower_let_pat_cont<F>(
        &mut self,
        (pat, at, alts, is_let): (Pat, &CstNode, &[&CstNode], bool),
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        alts_mode: IoMode,
        cont: F,
    ) -> Result<TypedExpr, String>
    where
        F: FnOnce(
                &mut Self,
                &BTreeMap<String, Binding>,
                &BTreeSet<String>,
            ) -> Result<TypedExpr, String>
            + 'static,
    {
        match pat {
            Pat::Wild => {
                let vn = self.fresh.fresh("_w");
                let tail = cont(self, env, scope)?;
                if is_let {
                    return Ok(tail);
                }
                Ok(TypedExpr {
                    expr: let_in(vn, rhs.expr, tail.expr),
                    is_float: tail.is_float,
                    is_str: tail.is_str,
                })
            }
            Pat::Var(raw) => {
                let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                let mut env2 = env.clone();
                erased::bind(&mut env2, &raw, &vn, rhs.is_float);
                let mut s2 = scope.clone();
                s2.insert(vn.clone());
                let tail = cont(self, &env2, &s2)?;
                if is_let {
                    let mut used = BTreeSet::new();
                    collect_free_vars(&tail.expr, &BTreeSet::new(), &mut used);
                    if !used.contains(&vn) {
                        return Ok(tail);
                    }
                }
                Ok(TypedExpr {
                    expr: let_in(vn, rhs.expr, tail.expr),
                    is_float: tail.is_float,
                    is_str: tail.is_str,
                })
            }
            pat => {
                let sv = self.fresh.fresh("_let");
                let mut s2 = scope.clone();
                s2.insert(sv.clone());
                let oe = env.clone();
                let mut sub = self.snapshot();
                let out = ArmOutput::default();
                let tail_flags = Rc::new(RefCell::new((false, false)));
                let arm_out = out.clone();
                let tf = tail_flags.clone();
                let mut cont_opt = Some(cont);
                let mut arms: Vec<PatArm<'static>> = vec![(
                    pat,
                    None,
                    Box::new(move |p_env, p_scope, fr| {
                        sub.fresh = fr.clone();
                        let mut env2 = oe.clone();
                        for (k, v) in p_env {
                            erased::bind(&mut env2, k, v, false);
                        }
                        let res = if let Some(c) = cont_opt.take() {
                            match c(&mut sub, &env2, p_scope) {
                                Ok(t) => {
                                    *tf.borrow_mut() = (t.is_float, t.is_str);
                                    t.expr
                                }
                                Err(err) => {
                                    arm_out.err.borrow_mut().get_or_insert(err);
                                    unit() // ADR 0307: the error is reported later
                                }
                            }
                        } else {
                            unreachable!("an arm is lowered once")
                        };
                        *fr = sub.fresh;
                        arm_out.funcs.borrow_mut().extend(sub.funcs);
                        arm_out.ctors.borrow_mut().push(sub.ctors);
                        res
                    }),
                )];
                for alt in alts {
                    arms.push(self.case_arm(alt, env, &out, alts_mode)?);
                }
                self.check_arms(at, &arms)?;
                let empty = BTreeMap::new();
                let body =
                    compile_pat_arms_or(&sv, arms, match_fail(), &empty, &s2, &mut self.fresh);
                self.take_arms(&out)?;
                let (is_float, is_str) = *tail_flags.borrow();
                Ok(TypedExpr {
                    expr: let_in(sv, rhs.expr, body),
                    is_float,
                    is_str,
                })
            }
        }
    }

    fn lower_do_block(
        &mut self,
        db: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let blk = db.child_rule("Block").unwrap();
        let acts = blk.find_all("DoAct");
        // The value of a `do` is that of its last action.
        match acts.last() {
            Some(a) if a.child_rule("Expr").is_some() && !a.has_token("<-") => {}
            Some(a) => return Err(unsupported_expression(a)),
            None => return Err(unsupported_expression(db)),
        }
        if self.in_grammar {
            let st_v = self.fresh.fresh("_gst");
            let mut s2 = scope.clone();
            s2.insert(st_v.clone());
            let body = self.lower_grammar_do(&acts, &st_v, env, &s2)?;
            return Ok(TypedExpr::scalar(self.lift_closure(
                vec![st_v],
                body,
                scope,
            )));
        }
        let monad = match self.decision(db) {
            Some(check::Decision::Sequence) => None,
            Some(check::Decision::Method { iface, index, dict }) => {
                Some(DoMonad { iface, index, dict })
            }
            _ => {
                return self.refuse(
                    db,
                    "cannot determine the monad of this `do`, or it has no `Monad` implementation",
                );
            }
        };
        if monad.is_none() {
            return match mode {
                IoMode::Run => self.lower_do_acts(&acts, None, env, scope),
                IoMode::Make => {
                    let io = self.fresh.fresh("_io");
                    let body = self.lower_do_acts(&acts, None, env, scope)?.expr;
                    Ok(TypedExpr::scalar(self.lift_closure(vec![io], body, scope)))
                }
            };
        }
        let e = self.lower_do_acts(&acts, monad.as_ref(), env, scope)?;
        Ok(if mode == IoMode::Run {
            TypedExpr::scalar(self.run_action(e.expr))
        } else {
            e
        })
    }

    /// `rhs` before `tail`, which sees its value as `vn`: a `let` in `IO`, `>>=` in `monad`.
    fn lower_bind(
        &mut self,
        monad: Option<&DoMonad>,
        vn: String,
        rhs: TypedExpr,
        tail: TypedExpr,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(m) = monad else {
            return Ok(TypedExpr {
                expr: let_in(vn, rhs.expr, tail.expr),
                is_float: tail.is_float,
                is_str: tail.is_str,
            });
        };
        let (bind, _) = self
            .method_value(&m.iface, m.index, &m.dict)
            .ok_or("no `>>=` in `Monad`")?;
        let next = self.lift_closure(vec![vn], tail.expr, scope);
        Ok(TypedExpr::scalar(call_closure(bind, vec![rhs.expr, next])))
    }

    fn lower_do_acts(
        &mut self,
        acts: &[&CstNode],
        monad: Option<&DoMonad>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let [act, rest @ ..] = acts else {
            unreachable!("the last action of a `do` is an expression")
        };
        if act.collect_text().split_whitespace().next() == Some("rewrite") {
            // Only the type of the rest of the `do` would change, but there is no value to run.
            return Err(unsupported_expression(act));
        }
        if let Some(nb) = act.child_rule("NonEmptyBlock") {
            let lbs = nb.find_all("LetBlock");
            return self.lower_do_lets(&lbs, rest, monad, env, scope);
        }
        let do_mode = if monad.is_none() {
            IoMode::Run
        } else {
            IoMode::Make
        };
        if act.has_token("<-") {
            let exprs = act.child_rules("Expr");
            let rhs_e = exprs.last().unwrap();
            let rhs = self.lower_expr_in(rhs_e, env, scope, do_mode)?;
            if let Some(dbn) = act.child_rule("DoBindName") {
                let bname = dbn.collect_text().trim().to_owned();
                let vn = self.fresh.fresh(&format!("_{}", clean_sym(&bname)));
                let mut env2 = env.clone();
                if bname != "_" {
                    env2.insert(
                        bname,
                        Binding::Val {
                            var: vn.clone(),
                            is_float: monad.is_none() && rhs.is_float,
                        },
                    );
                }
                let mut s2 = scope.clone();
                s2.insert(vn.clone());
                let tail = self.lower_do_acts(rest, monad, &env2, &s2)?;
                return self.lower_bind(monad, vn, rhs, tail, scope);
            }
            if exprs.len() > 1 {
                let pat = self.lower_pat(exprs[0])?;
                let rest_owned: Vec<CstNode> = rest.iter().map(|n| (*n).clone()).collect();
                let alts = alternatives(act);
                let inner = monad.cloned();
                let tail = move |sub: &mut Self, env2: &_, s2: &_| {
                    let refs: Vec<&CstNode> = rest_owned.iter().collect();
                    sub.lower_do_acts(&refs, inner.as_ref(), env2, s2)
                };
                if monad.is_none() {
                    return self.lower_let_pat_cont(
                        (pat, exprs[0], &alts, false),
                        rhs,
                        env,
                        scope,
                        do_mode,
                        tail,
                    );
                }
                let vn = self.fresh.fresh("_do");
                let mut s2 = scope.clone();
                s2.insert(vn.clone());
                let value = TypedExpr::scalar(var(&vn));
                let body = self.lower_let_pat_cont(
                    (pat, exprs[0], &alts, false),
                    value,
                    env,
                    &s2,
                    do_mode,
                    tail,
                )?;
                return self.lower_bind(monad, vn, rhs, body, scope);
            }
            let vn = self.fresh.fresh("_do");
            let mut s2 = scope.clone();
            s2.insert(vn.clone());
            let tail = self.lower_do_acts(rest, monad, env, &s2)?;
            return self.lower_bind(monad, vn, rhs, tail, scope);
        }
        if let Some(e) = act.child_rule("Expr") {
            let head = self.lower_expr_in(e, env, scope, do_mode)?;
            if rest.is_empty() {
                return Ok(head);
            }
            let tmp = self.fresh.fresh("_seq");
            let tail = self.lower_do_acts(rest, monad, env, scope)?;
            return self.lower_bind(monad, tmp, head, tail, scope);
        }
        Err(unsupported_expression(form(act)))
    }

    fn lower_do_lets(
        &mut self,
        lbs: &[&CstNode],
        rest_acts: &[&CstNode],
        monad: Option<&DoMonad>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut local_sigs = BTreeMap::new();
        for lb in lbs {
            if let Some(td) = lb.child_rule("TopDecl")
                && let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let sig = self.local_sig(lc, tyd);
                for nm in tyd.child_rules("Name") {
                    local_sigs.insert(clean_idr_name(nm), sig.clone());
                }
            }
        }
        self.lower_do_lets_with_sigs(lbs, &local_sigs, rest_acts, monad, env, scope)
    }

    fn lower_do_lets_with_sigs(
        &mut self,
        lbs: &[&CstNode],
        local_sigs: &BTreeMap<String, FnSig>,
        rest_acts: &[&CstNode],
        monad: Option<&DoMonad>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if lbs.is_empty() {
            return self.lower_do_acts(rest_acts, monad, env, scope);
        }
        let lb = lbs[0];
        let rest_lbs = &lbs[1..];
        if let Some(binder) = lb.child_rule("LetBinder") {
            let lhs = binder.child_rule("Expr").unwrap();
            let rhs_te = binder.child_rules("TypeExpr").into_iter().last().unwrap();
            if erased::is_zero(binder) {
                let mut env = env.clone();
                erased::bind_zero(lhs, &mut env);
                return self
                    .lower_do_lets_with_sigs(rest_lbs, local_sigs, rest_acts, monad, &env, scope);
            }
            if let Some((head, arg_names)) = extract_let_fn_head(lhs) {
                let env2 = self.lower_let_fn_binder(
                    binder,
                    &head,
                    &arg_names,
                    rhs_te,
                    local_sigs.get(&head),
                    env,
                    scope,
                )?;
                return self
                    .lower_do_lets_with_sigs(rest_lbs, local_sigs, rest_acts, monad, &env2, scope);
            }
            let rhs = self.lower_type_expr(rhs_te, env, scope)?;
            let pat = self.lower_pat(lhs)?;
            let rest_lbs_owned: Vec<CstNode> = rest_lbs.iter().map(|n| (*n).clone()).collect();
            let sigs_owned = local_sigs.clone();
            let rest_acts_owned: Vec<CstNode> = rest_acts.iter().map(|n| (*n).clone()).collect();
            let alts = alternatives(binder);
            let inner = monad.cloned();
            let alts_mode = if monad.is_none() {
                IoMode::Run
            } else {
                IoMode::Make
            };
            return self.lower_let_pat_cont(
                (pat, lhs, &alts, true),
                rhs,
                env,
                scope,
                alts_mode,
                move |sub, env2, s2| {
                    let lb_refs: Vec<&CstNode> = rest_lbs_owned.iter().collect();
                    let act_refs: Vec<&CstNode> = rest_acts_owned.iter().collect();
                    sub.lower_do_lets_with_sigs(
                        &lb_refs,
                        &sigs_owned,
                        &act_refs,
                        inner.as_ref(),
                        env2,
                        s2,
                    )
                },
            );
        }
        if lb.child_rule("TopDecl").is_some() {
            let env2 = self.lower_local_decls_block(lb, env, scope)?;
            return self
                .lower_do_lets_with_sigs(rest_lbs, local_sigs, rest_acts, monad, &env2, scope);
        }
        self.lower_do_lets_with_sigs(rest_lbs, local_sigs, rest_acts, monad, env, scope)
    }

    fn lower_grammar_do(
        &mut self,
        acts: &[&CstNode],
        st_var: &str,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let [act, rest @ ..] = acts else {
            unreachable!("the last action of a `do` is an expression")
        };
        if act.collect_text().split_whitespace().next() == Some("rewrite") {
            // Only the type of the rest of the `do` would change, but there is no value to run.
            return Err(unsupported_expression(act));
        }
        let bind = act.has_token("<-");
        if bind && act.child_rule("DoBindName").is_none() {
            return Err(unsupported_pattern(act));
        }
        // An action that is not the last is a bind without a name.
        if bind || !rest.is_empty() {
            let Some(rhs_e) = act.child_rule("Expr") else {
                return Err(unsupported_expression(form(act)));
            };
            let p_expr = self.lower_expr(rhs_e, env, scope)?.expr;
            let bname = act
                .child_rule("DoBindName")
                .map(|d| d.collect_text().trim().to_owned())
                .unwrap_or_else(|| "_".to_owned());
            let res_v = self.fresh.fresh("_pr");
            let pair_v = self.fresh.fresh("_pv");
            let val_v = self.fresh.fresh(&format!("_{}", clean_sym(&bname)));
            let st2_v = self.fresh.fresh("_gst2");
            let mut env2 = env.clone();
            if bname != "_" {
                env2.insert(
                    bname,
                    Binding::Val {
                        var: val_v.clone(),
                        is_float: false,
                    },
                );
            }
            let mut s2 = scope.clone();
            s2.insert(val_v.clone());
            s2.insert(st2_v.clone());
            let next_expr = if rest.is_empty() {
                make_con(
                    TAG_RIGHT,
                    "Right",
                    vec![make_con(
                        TAG_TUPLE2,
                        "_Tuple2",
                        vec![var(&val_v), var(&st2_v)],
                    )],
                )
            } else {
                self.lower_grammar_do(rest, &st2_v, &env2, &s2)?
            };
            return Ok(let_in(
                &res_v,
                call_closure(p_expr, vec![var(st_var)]),
                case_expr(
                    var(&res_v),
                    vec![
                        mimoid::frontend_ir::FrontendAlt {
                            tag: TAG_LEFT,
                            ctor_name: "Left".to_owned(),
                            bindings: vec![self.fresh.fresh("_err")],
                            body: var(&res_v),
                        },
                        mimoid::frontend_ir::FrontendAlt {
                            tag: TAG_RIGHT,
                            ctor_name: "Right".to_owned(),
                            bindings: vec![pair_v.clone()],
                            body: case_expr(
                                var(&pair_v),
                                vec![mimoid::frontend_ir::FrontendAlt {
                                    tag: TAG_TUPLE2,
                                    ctor_name: "_Tuple2".to_owned(),
                                    bindings: vec![val_v, st2_v],
                                    body: next_expr,
                                }],
                                None,
                            ),
                        },
                    ],
                    None,
                ),
            ));
        }
        let Some(e) = act.child_rule("Expr") else {
            return Err(unsupported_expression(form(act)));
        };
        let p_expr = self.lower_expr(e, env, scope)?.expr;
        Ok(call_closure(p_expr, vec![var(st_var)]))
    }

    fn lower_lam(
        &mut self,
        lam: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(nb) = lam.child_rule("NonEmptyBlock") {
            let av = self.fresh.fresh("_carg");
            let mut s2 = scope.clone();
            s2.insert(av.clone());
            let alts = nb.find_all("CaseAlt");
            let body = self.lower_case_alts(&av, &alts, env, &s2)?;
            return Ok(TypedExpr::scalar(self.lift_closure(vec![av], body, scope)));
        }
        if let Some(bl) = lam.child_rule("BindList")
            && let Some(te) = lam.child_rule("TypeExpr")
        {
            let mut env2 = env.clone();
            let mut s2 = scope.clone();
            let mut pvars = Vec::new();
            let mut pat_wraps: Vec<(Pat, String, CstNode)> = Vec::new();
            for bi in bl.child_rules("BindItem") {
                if let Some(se) = bi.child_rule("SimpleExpr") {
                    let mut pat = self.lower_pat(se)?;
                    if erased::is_zero(bi) {
                        pat = erased::without_value(&pat, erased::Kind::Value);
                    }
                    match pat {
                        Pat::Var(raw) => {
                            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                            erased::bind(&mut env2, &raw, &pv, false);
                            s2.insert(pv.clone());
                            pvars.push(pv);
                        }
                        Pat::Wild => {
                            let pv = self.fresh.fresh("_w");
                            s2.insert(pv.clone());
                            pvars.push(pv);
                        }
                        other => {
                            let pv = self.fresh.fresh("_lp");
                            s2.insert(pv.clone());
                            pvars.push(pv.clone());
                            pat_wraps.push((other, pv, se.clone()));
                        }
                    }
                } else {
                    let pv = self.fresh.fresh("_w");
                    s2.insert(pv.clone());
                    pvars.push(pv);
                }
            }
            let body = if pat_wraps.is_empty() {
                self.lower_type_expr(te, &env2, &s2)?.expr
            } else {
                self.lower_lam_pat_wraps(&pat_wraps, te, &env2, &s2)?
            };
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body, scope)));
        }
        // `\x impossible`: a function from an empty type, which is never called.
        self.builtin_value(1, |ctx, _| Ok(ctx.stop(lam, "impossible")))
    }

    fn lower_lam_pat_wraps(
        &mut self,
        wraps: &[(Pat, String, CstNode)],
        te: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if wraps.is_empty() {
            return Ok(self.lower_type_expr(te, env, scope)?.expr);
        }
        let (pat, pv, at) = wraps[0].clone();
        let rest: Vec<(Pat, String, CstNode)> = wraps[1..].to_vec();
        let te_owned = te.clone();
        Ok(self
            .lower_let_pat_cont(
                (pat, &at, &[], false),
                TypedExpr::scalar(var(&pv)),
                env,
                scope,
                IoMode::Make,
                move |sub, env2, s2| {
                    Ok(TypedExpr::scalar(
                        sub.lower_lam_pat_wraps(&rest, &te_owned, env2, s2)?,
                    ))
                },
            )?
            .expr)
    }

    fn lower_simple_expr(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_simple_expr_in(se, env, scope, IoMode::Make)
    }

    fn lower_simple_expr_in(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let core = check::lazy::core(se);
        if !std::ptr::eq(core, se) && self.decisions.implied(core).is_some() {
            return self.lower_simple_expr_untyped(se, env, scope, mode);
        }
        if std::ptr::eq(core, se)
            && let Some(step) = self.decisions.implied(se)
        {
            let inner = self.lower_simple_expr_untyped(se, env, scope, IoMode::Make)?;
            let e = with_prim(self.decisions.expr(se), inner);
            let stepped = self.step(se, step, e);
            return Ok(match (step, mode) {
                (check::lazy::Implied::Force(_), IoMode::Run) => {
                    TypedExpr::scalar(self.run_action(stepped.expr))
                }
                _ => stepped,
            });
        }
        let e = self.lower_simple_expr_untyped(se, env, scope, mode)?;
        Ok(with_prim(self.decisions.expr(se), e))
    }

    fn lower_simple_expr_untyped(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let Some(sre) = se.child_rule("SimplerExpr") else {
            return Err(unsupported_expression(form(se)));
        };
        let projs = se.child_rules("PostfixProj");
        if projs.is_empty() {
            return self.lower_simpler_expr(sre, env, scope, mode);
        }
        let cur = self.lower_simpler_expr(sre, env, scope, IoMode::Make)?;
        let mut cur = self.with_steps(sre, cur);
        for (i, pp) in projs.iter().enumerate() {
            let pp_mode = if i + 1 == projs.len() {
                mode
            } else {
                IoMode::Make
            };
            cur = self.lower_postfix_proj(pp, cur, pp_mode)?;
        }
        Ok(cur)
    }

    fn lower_simpler_expr(
        &mut self,
        sre: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        if let Some(rec) = sre.child_rule("Record") {
            let p = self.fresh.fresh("_updarg");
            let mut s2 = scope.clone();
            s2.insert(p.clone());
            let body = self.lower_update(rec, var(&p), env, &s2)?;
            return Ok(TypedExpr::scalar(self.lift_closure(vec![p], body, scope)));
        }
        if let Some(sl) = sre.child_rule("StrLit") {
            let mut whole: Option<FrontendExpr> = None;
            for part in str_lit_parts(sl)? {
                let part = match part {
                    StrPart::Text(s) => str_lit(s),
                    StrPart::Value(at, e) => {
                        let value = self.lower_expr(e, env, scope)?;
                        let ty = self.decisions.operands(at).0;
                        if let Some(text) =
                            self.lower_decided_name(at, vec![value.clone()], IoMode::Make)
                        {
                            text?.expr
                        } else if ty == Some(check::Prim::String) || (ty.is_none() && value.is_str)
                        {
                            value.expr
                        } else {
                            // The implementation gives the text of the value (ADR 0322).
                            match self.undecided(at, "interpolate")? {
                                Some(stop) => stop.expr,
                                None => value.expr,
                            }
                        }
                    }
                };
                whole = Some(match whole {
                    Some(w) => prim(PrimOp::Append, vec![w, part]),
                    None => part,
                });
            }
            let text = TypedExpr::text(whole.unwrap_or_else(|| str_lit("")));
            if let Some(r) = self.lower_decided_name(sl, vec![text.clone()], mode) {
                return r;
            }
            return Ok(text);
        }
        if let Some(lam) = sre.child_rule("Lam") {
            return self.lower_lam(lam, env, scope);
        }
        if let Some(be) = sre.child_rule("BracketedExpr") {
            return self.lower_bracketed_expr(be, env, scope, mode);
        }
        if let Some(le) = sre.child_rule("SnocListExpr") {
            // `[< a, b ]` is `Lin :< a :< b`.
            let [lin, snoc] = self.snoc_ctors(le)?;
            let mut cur = make_con(lin.1, lin.0, Vec::new());
            for e in le.child_rules("Expr") {
                let v = self.lower_expr(e, env, scope)?.expr;
                cur = make_con(snoc.1, snoc.0.clone(), vec![cur, v]);
            }
            return Ok(TypedExpr::scalar(cur));
        }
        if let Some(le) = plain_list(sre) {
            let (nil, cons) = match self.list_ctors(sre) {
                Ok(ctors) => ctors,
                Err(message) => return self.refuse(sre, &message),
            };
            let mut cur = make_con(nil.1, nil.0, Vec::new());
            for e in le.child_rules("Expr").into_iter().rev() {
                let v = self.lower_expr(e, env, scope)?.expr;
                cur = make_con(cons.1, cons.0.clone(), vec![v, cur]);
            }
            return Ok(TypedExpr::scalar(cur));
        }
        if let Some(a) = sre.child_rule("Atom") {
            if let Some(c) = a.child_rule("Constant") {
                return self.lower_constant(c, false);
            }
            if let Some(nm) = a.child_rule("Name") {
                if let Some(r) =
                    self.lower_decided_name_with_braces(nm, Vec::new(), &[], env, scope, mode)
                {
                    return r;
                }
                let raw = clean_idr_name(nm);
                if self.is_builtin_bool_ctor(&raw) {
                    return Ok(TypedExpr::scalar(bool_lit(raw == "True")));
                }
                let resolved = self.resolve(nm, &raw, env)?;
                if let Resolved::Local(b) = resolved {
                    return self.eval_binding_with_scope(nm, &b, env, scope, mode);
                }
                if let Resolved::Ctor {
                    sym: cname,
                    tag,
                    arity,
                } = resolved
                {
                    if self.is_nat_ctor(&cname) {
                        if arity == 0 {
                            return Ok(TypedExpr::scalar(exact::lit(0)));
                        }
                        let n = self.fresh.fresh("_n");
                        let body = successor(var(&n));
                        return Ok(TypedExpr::scalar(self.lift_closure(
                            vec![n],
                            body,
                            &BTreeSet::new(),
                        )));
                    }
                    let ctor_imps = if self.tables.record_ctors.contains_key(&cname) {
                        Vec::new()
                    } else {
                        self.tables
                            .ctor_implicits
                            .get(&cname)
                            .cloned()
                            .unwrap_or_default()
                    };
                    let passed_imps: Vec<(usize, implicits::ImplicitParam)> =
                        ctor_imps.iter().cloned().enumerate().collect();
                    let ctor_ty = self.tables.ctor_types.get(&cname).map(|f| f.ty.clone());
                    let (imp_exprs, lets) = self.lower_passed_implicits(
                        nm,
                        &passed_imps,
                        &ctor_imps,
                        ctor_ty.as_ref(),
                        &[],
                        &mut [],
                        env,
                        scope,
                    )?;
                    let nimps = imp_exprs.len();
                    if nimps > 0 {
                        self.ctors.get_or_register(&cname, nimps + arity);
                    }
                    let wrap = |e: FrontendExpr| {
                        lets.into_iter()
                            .rev()
                            .fold(e, |acc, (name, val)| let_in(name, val, acc))
                    };
                    if arity == 0 {
                        return Ok(TypedExpr::scalar(wrap(make_con(tag, cname, imp_exprs))));
                    }
                    let mut imp_vars = Vec::with_capacity(nimps);
                    let mut imp_binds = Vec::with_capacity(nimps);
                    let mut cscope = BTreeSet::new();
                    for ie in imp_exprs {
                        let iv = self.fresh.fresh("_ci");
                        cscope.insert(iv.clone());
                        imp_vars.push(var(&iv));
                        imp_binds.push((iv, ie));
                    }
                    let ps: Vec<String> = (0..arity)
                        .map(|i| self.fresh.fresh(&format!("_ca{i}")))
                        .collect();
                    let mut fields = imp_vars;
                    fields.extend(ps.iter().map(var));
                    let body = make_con(tag, cname.clone(), fields);
                    let ps = self.with_erased_params(&cname, ps);
                    let lam = self.lift_closure(ps, body, &cscope);
                    let bound = imp_binds
                        .into_iter()
                        .rev()
                        .fold(lam, |acc, (iv, ie)| let_in(iv, ie, acc));
                    return Ok(TypedExpr::scalar(wrap(bound)));
                }
                if let Resolved::Fn { sym, .. } = &resolved {
                    let sym = sym.clone();
                    let prefix = self.block_prefix_args(nm, &sym, env)?;
                    if !prefix.is_empty() {
                        return self.lower_idr_call(nm, resolved, prefix, mode);
                    }
                }
                if let Resolved::Fn {
                    sym,
                    arity,
                    ret_float,
                } = resolved
                {
                    let returns_io = self.fn_returns_io(&sym);
                    let mut prefix = self.decided_dicts(nm);
                    let ndicts = prefix.len();
                    let passed_imps = self.tables.passed_implicits(&sym);
                    let all_imps = self
                        .tables
                        .fn_implicits
                        .get(&sym)
                        .cloned()
                        .unwrap_or_default();
                    let fn_ty = self.tables.fn_types.get(&sym).map(|f| f.ty.clone());
                    if let Some(kept_imps) = self
                        .decisions
                        .kept_fn_implicits
                        .get(&nm.span.start.offset)
                        .cloned()
                    {
                        let mask = self.erasure_mask(&sym);
                        return self.lower_kept_fn_closure(
                            nm,
                            &kept_imps,
                            &all_imps,
                            &passed_imps,
                            prefix,
                            fn_ty.as_ref(),
                            &[],
                            arity,
                            mask.as_deref(),
                            Some((&sym, returns_io)),
                            None,
                            env,
                            scope,
                        );
                    }
                    let (imp_exprs, lets) = self.lower_passed_implicits(
                        nm,
                        &passed_imps,
                        &all_imps,
                        fn_ty.as_ref(),
                        &[],
                        &mut [],
                        env,
                        scope,
                    )?;
                    let nimps = imp_exprs.len();
                    prefix.extend(imp_exprs);
                    let wrap = |e: FrontendExpr| {
                        lets.into_iter()
                            .rev()
                            .fold(e, |body, (v, rhs)| let_in(v, rhs, body))
                    };
                    if let Some(mask) = self.erasure_mask(&sym)
                        && mask.contains(&true)
                    {
                        let full: Vec<bool> = std::iter::repeat_n(false, ndicts + nimps)
                            .chain(mask)
                            .collect();
                        let total = full.len();
                        return Ok(TypedExpr::scalar(wrap(
                            self.masked_call_io(&sym, prefix, total, &full, returns_io, mode),
                        )));
                    }
                    if arity == 0 {
                        if returns_io {
                            return Ok(match mode {
                                IoMode::Run => TypedExpr {
                                    expr: wrap(app(sym, prefix)),
                                    is_float: ret_float,
                                    is_str: false,
                                },
                                IoMode::Make => {
                                    TypedExpr::scalar(wrap(self.wrap_io_call(&sym, prefix)))
                                }
                            });
                        }
                        let call = app(sym, prefix);
                        return Ok(if mode == IoMode::Run {
                            TypedExpr::scalar(wrap(self.run_action(call)))
                        } else {
                            TypedExpr {
                                expr: wrap(call),
                                is_float: ret_float,
                                is_str: false,
                            }
                        });
                    }
                    if !prefix.is_empty() {
                        return Ok(TypedExpr::scalar(wrap(self.partial_app_io(
                            &sym,
                            prefix,
                            Vec::new(),
                            arity,
                            returns_io,
                        ))));
                    }
                    return Ok(TypedExpr::scalar(self.eta_closure_io(
                        &sym,
                        Vec::new(),
                        arity,
                        returns_io,
                    )));
                }
                let Resolved::Builtin(raw) = resolved else {
                    unreachable!("every other resolution returned above")
                };
                if raw == "empty" {
                    return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
                }
                if raw == "unsafePerformIO" {
                    return self.builtin_value(1, |ctx, args| {
                        Ok(TypedExpr::scalar(
                            ctx.run_action(args.into_iter().next().unwrap().expr),
                        ))
                    });
                }
                if matches!(raw.as_str(), "fst" | "snd") {
                    let p = self.fresh.fresh("_p");
                    let body = self.pair_part(raw == "fst", var(&p));
                    let f = self.lift_closure(vec![p], body, &BTreeSet::new());
                    return Ok(TypedExpr::scalar(f));
                }
                if raw == "cast" {
                    let (from, to) = self.decisions.operands(nm);
                    if (from.is_none() || to.is_none())
                        && let Some(stop) = self.undecided(nm, &raw)?
                    {
                        return Ok(stop);
                    }
                    let x = self.fresh.fresh("_x");
                    let arg = with_prim(from, TypedExpr::scalar(var(&x)));
                    let body = self.lower_cast(arg, from, to).expr;
                    let f = self.lift_closure(vec![x], body, &BTreeSet::new());
                    return Ok(TypedExpr::scalar(f));
                }
                if raw == "length" {
                    let x = self.fresh.fresh("_x");
                    let body = self.lower_length(nm, TypedExpr::scalar(var(&x)))?.expr;
                    let f = self.lift_closure(vec![x], body, &BTreeSet::new());
                    return Ok(TypedExpr::scalar(f));
                }
                if matches!(raw.as_str(), "print" | "printLn" | "show") {
                    if let Some(stop) = self.undecided(nm, &raw)? {
                        return Ok(stop);
                    }
                    let x = self.fresh.fresh("_x");
                    let body = self
                        .lower_builtin_call_mode(
                            &raw,
                            vec![TypedExpr::scalar(var(&x))],
                            IoMode::Make,
                        )
                        .expect("the name has a lowering for one argument")
                        .expr;
                    let f = self.lift_closure(vec![x], body, &BTreeSet::new());
                    return Ok(TypedExpr::scalar(f));
                }
                if let Some(arity) = plain_arity(&raw) {
                    return self.lower_partial_builtin(nm, &raw, Vec::new(), arity);
                }
                if UNIMPLEMENTED.contains(&raw.as_str()) || raw.starts_with("prim__") {
                    // A function that is only passed does not stop the program.
                    return self.builtin_value(1, |ctx, _| ctx.missing_name(nm, &raw));
                }
                if raw == "isWindows" {
                    return Ok(TypedExpr::scalar(bool_lit(false)));
                }
                if raw == "pi" {
                    return Ok(TypedExpr::float(float_lit(std::f64::consts::PI)));
                }
                if BUILTIN_OPS.contains(&raw.as_str()) {
                    return self.builtin_value(2, |ctx, mut args| {
                        let (operand, _) = ctx.decisions.operands(nm);
                        let r = with_prim(operand, args.pop().expect("there are two"));
                        let l = with_prim(operand, args.pop().expect("there are two"));
                        ctx.combine_idr_op(l, nm, &raw, r, IoMode::Make)
                    });
                }
                return self.missing_name(nm, &raw);
            }
            if hole::is_hole(a) {
                let h = self.lower_hole(a, env)?;
                if mode == IoMode::Run
                    && matches!(self.decisions.hole(a), Some(hole::HoleValue::Variable(_)))
                {
                    return Ok(TypedExpr::scalar(self.run_action(h.expr)));
                }
                return Ok(h);
            }
            if matches!(a.collect_text().trim(), "Type" | "%World" | "%MkWorld") {
                // A type and the token of the world have no value at run time.
                return Ok(TypedExpr::scalar(unit())); // ADR 0307: a type
            }
            return Err(unsupported_expression(a));
        }
        Err(unsupported_expression(
            sre.child_rule("ListExpr").unwrap_or(form(sre)),
        ))
    }

    /// The constructors that the list literal `sre` stands for, or the error that its type has
    /// none.
    fn list_ctors(&self, sre: &CstNode) -> Result<(CtorTag, CtorTag), String> {
        match self.decision(sre) {
            Some(check::Decision::ListOf { nil, cons }) => Ok((nil, cons)),
            Some(check::Decision::NoList(name)) => {
                Err(format!("`{name}` has no `Nil` and `::` for a list literal"))
            }
            _ => Ok((("Nil".to_owned(), TAG_NIL), ("Cons".to_owned(), TAG_CONS))),
        }
    }

    /// The constructors `Lin` and `:<`, as `at` sees them.
    fn snoc_ctors(&mut self, at: &CstNode) -> Result<[(String, u32); 2], String> {
        let mut ctor = |name| self.resolve_pat_ctor(at, name)?.ok_or(unresolved_name(at));
        Ok([ctor("Lin")?, ctor(":<")?])
    }

    fn lower_bracketed_expr(
        &mut self,
        be: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        // `(- e)` is a negation, not a section.
        if let Some(tree) = negated(be).and_then(|n| split_prefix(be, n, &self.fixities)) {
            return self.lower_op_tree(&tree, env, scope, IoMode::Make);
        }
        // Section `(+ rhs)`
        if let Some(iop) = be.child_rule("IOperator")
            && let Some(e) = be.child_rule("Expr")
        {
            let mut op = iop.collect_text().trim().to_owned();
            if let Some(inner) = op.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
                op = inner.trim().to_owned();
            }
            let rhs = self.lower_expr(e, env, scope)?;
            let av = self.fresh.fresh("_sec");
            let body = self
                .combine_idr_op_in(
                    TypedExpr::scalar(var(&av)),
                    iop,
                    &op,
                    rhs,
                    env,
                    scope,
                    IoMode::Make,
                )?
                .expr;
            return Ok(TypedExpr::scalar(self.lift_closure(vec![av], body, scope)));
        }
        // Check `(<expr> <op>)` right section or `()`
        let tes = be.child_rules("TypeExpr");
        if let Some(pair) = self.lower_dpair(be, env, scope)? {
            return Ok(pair);
        }
        if let Some(n) = unread_bracket(be) {
            return Err(unsupported_expression(n));
        }
        if let Some(iop) = be.child_rule("IOperator")
            && let [te] = tes[..]
        {
            // `(x +)`
            let l = self.lower_type_expr(te, env, scope)?;
            let (lv, rv) = (self.fresh.fresh("_l"), self.fresh.fresh("_sec"));
            let op = iop
                .collect_text()
                .trim()
                .trim_matches('`')
                .trim()
                .to_owned();
            let left = TypedExpr {
                expr: var(&lv),
                ..l.clone()
            };
            let body = self
                .combine_idr_op_in(
                    left,
                    iop,
                    &op,
                    TypedExpr::scalar(var(&rv)),
                    env,
                    scope,
                    IoMode::Make,
                )?
                .expr;
            let f = self.lift_closure(vec![rv], body, &BTreeSet::from([lv.clone()]));
            return Ok(TypedExpr::scalar(let_in(lv, l.expr, f)));
        }
        if tes.is_empty()
            && be.child_rule("Tuple").is_none()
            && be.child_rule("NonEmptyTuple").is_none()
        {
            return Ok(TypedExpr::scalar(unit())); // ADR 0307: `()`
        }
        let tuple_items = be
            .child_rule("Tuple")
            .and_then(|t| t.child_rule("NonEmptyTuple"))
            .or_else(|| be.child_rule("NonEmptyTuple"))
            .map(|net| net.child_rules("TypeExpr"))
            .unwrap_or_default();
        if tes.len() == 1 && tuple_items.is_empty() {
            return self.lower_type_expr_in(tes[0], env, scope, mode);
        }
        let mut items = Vec::with_capacity(tes.len() + tuple_items.len());
        for te in &tes {
            items.push(self.lower_type_expr(te, env, scope)?);
        }
        for te in &tuple_items {
            items.push(self.lower_type_expr(te, env, scope)?);
        }
        if items.len() == 1 {
            return Ok(items.into_iter().next().unwrap());
        }
        if items.is_empty() {
            return Ok(TypedExpr::scalar(unit())); // ADR 0307: `()`
        }
        Ok(TypedExpr::scalar(self.build_tuple_expr(
            items.into_iter().map(|t| t.expr).collect(),
        )))
    }

    fn extract_clause_arg_pats(&mut self, ca: &CstNode) -> Result<Vec<Pat>, String> {
        let Some(lhs) = extract_clause_lhs_from_ca(ca, &self.fixities) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for arg in &lhs.args {
            if !matches!(arg, ClauseArg::Brace(_)) {
                out.push(self.lower_clause_arg_pat(arg)?);
            }
        }
        Ok(out)
    }

    fn lower_clause_arg_pat(&mut self, arg: &ClauseArg<'_>) -> Result<Pat, String> {
        match arg {
            ClauseArg::Brace(_) => Ok(Pat::Wild), // ADR 0307: an implicit argument
            ClauseArg::Node(n) => self.lower_pat(n),
            ClauseArg::Infix {
                op,
                op_node,
                lhs,
                rhs,
            } => {
                let lpat = self.lower_clause_arg_pat(lhs)?;
                let rpat = self.lower_clause_arg_pat(rhs)?;
                self.combine_pat_infix(op_node, op, lpat, rpat)
            }
        }
    }

    fn lower_pat(&mut self, node: &CstNode) -> Result<Pat, String> {
        if self.values_after_bar
            && matches!(node.kind.as_str(), "OpExpr" | "OpExprBase" | "AppExpr")
            && self.is_forced(node)
        {
            return Ok(Pat::Wild); // ADR 0307: the patterns after `|` decide the value
        }
        match node.kind.as_str() {
            "TypeExpr" | "Expr" => match node
                .child_rule("OpExpr")
                .or_else(|| node.child_rule("Expr"))
            {
                Some(o) => self.lower_pat(o),
                None => Err(unsupported_pattern(form(node))),
            },
            "OpExpr" => self.lower_pat_node(node),
            "OpExprBase" => {
                let Some(tree) = split_op_expr_base(node, &self.fixities) else {
                    return Err(unsupported_pattern(node));
                };
                self.lower_pat_op_tree(&tree)
            }
            "AppExpr" => self.lower_pat_app(node),
            "SimpleExpr" => self.lower_simple_pat(node),
            "SimplerExpr" => self.lower_simpler_pat(node),
            _ => Err(unsupported_pattern(node)),
        }
    }

    fn lower_pat_node(&mut self, oe: &CstNode) -> Result<Pat, String> {
        let Some(oeb) = oe.child_rule("OpExprBase") else {
            return Err(unsupported_pattern(form(oe)));
        };
        let Some(tree) = split_op_expr_base(oeb, &self.fixities) else {
            return Err(unsupported_pattern(oeb));
        };
        self.lower_pat_op_tree(&tree)
    }

    fn lower_pat_op_tree(&mut self, tree: &OpTree<'_>) -> Result<Pat, String> {
        match tree {
            OpTree::Atom(n) => self.lower_pat(n),
            OpTree::Prefix { node, op, operand } => match operand.as_ref() {
                OpTree::Atom(n)
                    if op.collect_text().trim() == "-"
                        && let Some(c) = number::whole_constant(n) =>
                {
                    self.lower_constant_pat(c, true)
                }
                _ => Err(unsupported_pattern(node)),
            },
            OpTree::BinOp {
                op,
                op_node,
                lhs,
                rhs,
            } => {
                let lpat = self.lower_pat_op_tree(lhs)?;
                let rpat = self.lower_pat_op_tree(rhs)?;
                self.combine_pat_infix(op_node, op, lpat, rpat)
            }
        }
    }

    fn combine_pat_infix(
        &mut self,
        op_node: &CstNode,
        op: &str,
        lpat: Pat,
        rpat: Pat,
    ) -> Result<Pat, String> {
        if let Some((ctor, tag)) = self.resolve_pat_ctor(op_node, op)? {
            let ty = self.tables.ctor_types.get(&ctor);
            let kinds = ty.map(|f| erased::explicit(&f.ty)).unwrap_or_default();
            let nimps = self.tables.ctor_implicits.get(&ctor).map_or(0, Vec::len);
            let mut explicit = vec![lpat, rpat];
            for (p, kind) in explicit.iter_mut().zip(kinds) {
                if let Some(kind) = kind {
                    *p = erased::without_value(p, kind);
                }
            }
            let mut args = vec![Pat::Wild; nimps];
            args.extend(explicit);
            if nimps > 0 {
                self.ctors.get_or_register(&ctor, args.len());
            }
            return Ok(Pat::Con { ctor, tag, args });
        }
        match op {
            "::" => Ok(Pat::Con {
                ctor: "Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![lpat, rpat],
            }),
            "," | "#" => Ok(self.build_tuple_pat(vec![lpat, rpat])),
            // No value has a constructor that the inputs do not declare: the names that would
            // make one stop the program first.
            _ if is_stdlib_module(&self.module_path) => Ok(Pat::Con {
                tag: self.ctors.get_or_register(op, 2),
                ctor: op.to_owned(),
                args: vec![lpat, rpat],
            }),
            _ => Err(unresolved_name(op_node)),
        }
    }

    /// Give the implementations and the default methods of the prelude, which every module that uses
    /// them has, the names of this module. Their bodies call functions of the module.
    fn name_builtin_functions(&mut self) {
        let names: BTreeMap<String, String> = self
            .funcs
            .iter()
            .filter(|f| f.name.starts_with("__bi_") || f.name.starts_with("__bd_"))
            .map(|f| (f.name.clone(), self.gen_sym(&f.name)))
            .collect();
        for f in &mut self.funcs {
            if let Some(name) = names.get(&f.name) {
                f.name = name.clone();
            }
            mimoid_lang_common::ir::rename_func_refs_map(&mut f.body, &names);
        }
    }

    /// The parameters of the function that makes a value of the constructor `ctor`, where `params`
    /// are those for the fields with a value.
    fn with_erased_params(&mut self, ctor: &str, params: Vec<String>) -> Vec<String> {
        let tables = self.tables.clone();
        let record = tables.record_ctors.get(ctor);
        let Some(r) = record.and_then(|r| tables.records.get(r)) else {
            return params;
        };
        let mut before = r.erased_fields.iter().filter_map(|e| e.before).peekable();
        let mut out = Vec::new();
        for (i, p) in params.into_iter().enumerate() {
            while before.next_if(|&n| n <= i).is_some() {
                out.push(self.fresh.fresh("_erased"));
            }
            out.push(p);
        }
        out.extend(before.map(|_| self.fresh.fresh("_erased")));
        out
    }

    fn lower_pat_record_ctor(
        &mut self,
        pat_off: usize,
        r: &tables::RecordInfo,
        args: &[&CstNode],
    ) -> Result<Pat, String> {
        let slots = tables::map_record_ctor_args(r, args)?.slots;
        let mut pat_args = Vec::with_capacity(r.fields.len());
        for (i, slot) in slots.into_iter().enumerate() {
            match slot {
                Some(tables::RecArg::Expr(e)) => pat_args.push(self.lower_pat(e)?),
                Some(tables::RecArg::Shorthand(sna)) => {
                    pat_args.push(Pat::Var(clean_idr_name(sna)));
                }
                Some(tables::RecArg::Dict(de)) => pat_args.push(self.lower_pat(de)?),
                None => {
                    if r.field_metas[i].auto {
                        pat_args.push(Pat::Var(format!("__ad_{pat_off}_{i}")));
                    } else {
                        pat_args.push(Pat::Wild); // ADR 0307: a field that is not named
                    }
                }
            }
        }
        Ok(Pat::Con {
            ctor: r.ctor_sym.clone(),
            tag: r.tag,
            args: pat_args,
        })
    }

    fn lower_pat_app(&mut self, ae: &CstNode) -> Result<Pat, String> {
        if let Some(p) = self.lower_negative_pat(ae)? {
            return Ok(p);
        }
        if let Some(le) = ae.child_rule("LazyExpr")
            && lazy_word(le) == "Delay"
            && let Some(p) = le.child_rule("SimpleExpr")
        {
            lazy_value::register_thunk(&mut self.ctors);
            return Ok(Pat::Delay(Box::new(self.lower_simple_pat(p)?)));
        }
        let Some(se) = ae.child_rule("SimpleExpr") else {
            return Err(unsupported_pattern(form(ae)));
        };
        let arg_nodes = ae.child_rules("ArgExpr");
        if arg_nodes.is_empty() {
            return self.lower_simple_pat(se);
        }
        let nm_opt = tables::simple_name(se);
        let cname = nm_opt
            .map(clean_idr_name)
            .unwrap_or_else(|| se.collect_text().trim().to_owned());
        let (ctor, tag) = match self.resolve_pat_ctor(nm_opt.unwrap_or(se), &cname)? {
            Some(pair) => pair,
            None if is_stdlib_module(&self.module_path) => {
                let short = cname.rsplit('.').next().unwrap_or(&cname).to_owned();
                let tag = self.ctors.get_or_register(&short, arg_nodes.len());
                (short, tag)
            }
            None => return Err(unresolved_name(se)),
        };
        if let Some(rname) = self.tables.record_ctors.get(&ctor).cloned()
            && let Some(r) = self.tables.records.get(&rname).cloned()
        {
            return self.lower_pat_record_ctor(ae.span.start.offset, &r, &arg_nodes);
        }
        let ty = self.tables.ctor_types.get(&ctor).map(|f| f.ty.clone());
        let kinds = ty.as_ref().map(erased::explicit).unwrap_or_default();
        let implicits = erased_implicit_env_opt(ty.as_ref());
        let ctor_imps = self
            .tables
            .ctor_implicits
            .get(&ctor)
            .cloned()
            .unwrap_or_default();
        let brace_arg_nodes: Vec<&CstNode> = arg_nodes
            .iter()
            .copied()
            .filter(|an| an.child_rule("BraceArgs").is_some())
            .collect();
        let (named_braces, _) = implicits::extract_brace_args(&brace_arg_nodes);
        let mut names = Vec::new();
        let mut imp_pats = Vec::with_capacity(ctor_imps.len());
        for imp in &ctor_imps {
            match named_braces.iter().find(|(n, _)| n == &imp.name) {
                Some((_, Some(pat_te))) => imp_pats.push(self.lower_pat(pat_te)?),
                Some((_, None)) => imp_pats.push(Pat::Var(imp.name.clone())),
                None => imp_pats.push(Pat::Wild), // ADR 0307: omitted implicit pattern field binds nothing
            }
        }
        let mut args = Vec::with_capacity(arg_nodes.len());
        for an in arg_nodes {
            if let Some(ase) = an.child_rule("SimpleExpr") {
                let p = self.lower_simple_pat(ase)?;
                args.push(match kinds.get(args.len()).copied().flatten() {
                    Some(kind) => erased::without_value(&p, kind),
                    None => p,
                });
            } else if let Some(ba) = an.child_rule("BraceArgs") {
                let (bound, tested) = Self::implicit_names_excluding(ba, &implicits, &ctor_imps);
                names.extend(bound);
                if let Some((at, name)) = tested {
                    self.no_value(&at, &name)?;
                }
            }
        }
        if self.is_nat_ctor(&ctor) {
            let Some(inner) = args.pop() else {
                return Err(unsupported_pattern(ae));
            };
            return Ok(Pat::Succ(Box::new(inner)));
        }
        let mut all_args = imp_pats;
        all_args.extend(args);
        if !ctor_imps.is_empty() {
            self.ctors.get_or_register(&ctor, all_args.len());
        }
        Ok(erased::with_names(
            names,
            Pat::Con {
                ctor,
                tag,
                args: all_args,
            },
        ))
    }

    /// Whether `sym` is `Z` or `S` of the `Nat` of the prelude, whose values are integers
    /// from zero on, as the literals and the arithmetic give them.
    pub(super) fn is_nat_ctor(&self, sym: &str) -> bool {
        matches!(sym, "Z" | "S")
            && self
                .tables
                .types
                .contains_key(&(ModulePath(Vec::new()), "Nat".to_owned()))
    }

    /// The pattern of a negative number, if `node` starts with an operator.
    fn lower_negative_pat(&mut self, node: &CstNode) -> Result<Option<Pat>, String> {
        if node.child_rule("IOperator").is_none() || node.child_rule("Expr").is_none() {
            return Ok(None);
        }
        let tree = negated(node).and_then(|n| split_prefix(node, n, &self.fixities));
        match tree {
            Some(tree) => self.lower_pat_op_tree(&tree).map(Some),
            None => Err(unsupported_pattern(node)),
        }
    }

    fn lower_simple_pat(&mut self, se: &CstNode) -> Result<Pat, String> {
        let Some(sre) = se.child_rule("SimplerExpr") else {
            return Err(unsupported_pattern(form(se)));
        };
        if let Some(p) = se.child_rule("PostfixProj") {
            return Err(unsupported_pattern(p));
        }
        self.lower_simpler_pat(sre)
    }

    fn lower_simpler_pat(&mut self, sre: &CstNode) -> Result<Pat, String> {
        if let Some(un) = sre.child_rule("UserName")
            && let Some(inner_se) = sre.child_rule("SimpleExpr")
        {
            let name = un.collect_text().trim().to_owned();
            return Ok(Pat::As(name, Box::new(self.lower_simple_pat(inner_se)?)));
        }
        if let Some(sl) = sre.child_rule("StrLit") {
            return Ok(Pat::Str(extract_str_lit(sl)?));
        }
        if let Some(be) = sre.child_rule("BracketedExpr") {
            if let Some(p) = self.lower_negative_pat(be)? {
                return Ok(p);
            }
            if let Some(p) = self.lower_dpair_pat(be)? {
                return Ok(p);
            }
            if let Some(n) = unread_bracket(be).or_else(|| be.child_rule("IOperator")) {
                return Err(unsupported_pattern(n));
            }
            let mut items = Vec::new();
            for te in be.child_rules("TypeExpr") {
                items.push(self.lower_pat(te)?);
            }
            if let Some(net) = be
                .child_rule("Tuple")
                .and_then(|t| t.child_rule("NonEmptyTuple"))
                .or_else(|| be.child_rule("NonEmptyTuple"))
            {
                for te in net.child_rules("TypeExpr") {
                    items.push(self.lower_pat(te)?);
                }
            }
            if items.len() == 1 {
                return Ok(items.into_iter().next().unwrap());
            }
            if !items.is_empty() {
                return Ok(self.build_tuple_pat(items));
            }
            // `()`
            return Ok(Pat::Wild); // ADR 0307: `()`
        }
        if let Some(le) = sre.child_rule("SnocListExpr") {
            let [lin, snoc] = self.snoc_ctors(le)?;
            let mut cur = Pat::Con {
                ctor: lin.0,
                tag: lin.1,
                args: Vec::new(),
            };
            for e in le.child_rules("Expr") {
                cur = Pat::Con {
                    ctor: snoc.0.clone(),
                    tag: snoc.1,
                    args: vec![cur, self.lower_pat(e)?],
                };
            }
            return Ok(cur);
        }
        if let Some(le) = plain_list(sre) {
            let (nil, cons) = self.list_ctors(sre).map_err(|message| {
                format!(
                    "{}:{}: {message}",
                    sre.span.start.line, sre.span.start.column
                )
            })?;
            let mut cur = Pat::Con {
                ctor: nil.0,
                tag: nil.1,
                args: Vec::new(),
            };
            for e in le.child_rules("Expr").into_iter().rev() {
                let p = self.lower_pat(e)?;
                cur = Pat::Con {
                    ctor: cons.0.clone(),
                    tag: cons.1,
                    args: vec![p, cur],
                };
            }
            return Ok(cur);
        }
        if let Some(a) = sre.child_rule("Atom") {
            if let Some(c) = a.child_rule("Constant") {
                if c.child_rule("PrimType").is_some() {
                    return Err(unsupported_pattern(form(c)));
                }
                return self.lower_constant_pat(c, false);
            }
            if let Some(nm) = a.child_rule("Name") {
                let raw = clean_idr_name(nm);
                if self.is_builtin_bool_ctor(&raw) {
                    return Ok(Pat::Bool(raw == "True"));
                }
                return Ok(match self.resolve_pat_ctor(nm, &raw)? {
                    Some((ctor, tag)) => {
                        if let Some(rname) = self.tables.record_ctors.get(&ctor).cloned()
                            && let Some(r) = self.tables.records.get(&rname).cloned()
                        {
                            return self.lower_pat_record_ctor(sre.span.start.offset, &r, &[]);
                        }
                        if self.is_nat_ctor(&ctor) {
                            return Ok(Pat::BigInt {
                                neg: false,
                                words: vec![0],
                            });
                        }
                        let nimps = self.tables.ctor_implicits.get(&ctor).map_or(0, Vec::len);
                        if nimps > 0 {
                            self.ctors.get_or_register(&ctor, nimps);
                        }
                        Pat::Con {
                            ctor,
                            tag,
                            args: vec![Pat::Wild; nimps],
                        }
                    }
                    None if is_stdlib_module(&self.module_path)
                        && raw.len() > 1
                        && raw.starts_with(|c: char| c.is_ascii_uppercase()) =>
                    {
                        let short = raw.rsplit('.').next().unwrap_or(&raw).to_owned();
                        let tag = self.ctors.get_or_register(&short, 0);
                        Pat::Con {
                            ctor: short,
                            tag,
                            args: Vec::new(),
                        }
                    }
                    None => Pat::Var(raw),
                });
            }
            if let Some(u) = a.child_rule("Underscore") {
                let wild = format!("%wild_{}", u.span.start.offset);
                if self.decisions.used_wilds.contains(&wild) {
                    return Ok(Pat::Var(wild));
                }
                return Ok(Pat::Wild); // ADR 0307: `_` not referenced by any decided value
            }
            if a.collect_text().trim() == "%MkWorld" {
                return Ok(Pat::Wild); // ADR 0307: the token of the world has one value
            }
            return Err(unsupported_pattern(a));
        }
        if let Some(te) = sre.child_rule("TypeExpr")
            && sre.collect_text().trim().starts_with(".(")
        {
            // The other patterns decide the value of `.(e)`, which is not tested.
            let _ = te;
            return Ok(Pat::Wild); // ADR 0307: `.(e)`
        }
        Err(unsupported_pattern(form(sre)))
    }

    fn eval_binding(&mut self, nm: &CstNode, b: &Binding) -> Result<TypedExpr, String> {
        self.eval_binding_in(nm, b, IoMode::Make)
    }

    fn eval_binding_in(
        &mut self,
        nm: &CstNode,
        b: &Binding,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let empty_env = BTreeMap::new();
        let empty_scope = BTreeSet::new();
        self.eval_binding_with_scope(nm, b, &empty_env, &empty_scope, mode)
    }

    fn eval_binding_with_scope(
        &mut self,
        nm: &CstNode,
        b: &Binding,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        Ok(match b {
            Binding::Val { var: v, is_float } => {
                if let Some(kept_imps) = self
                    .decisions
                    .kept_fn_implicits
                    .get(&nm.span.start.offset)
                    .cloned()
                {
                    let (all_imps, exp_ar) = self
                        .decisions
                        .local_val_implicits
                        .get(&nm.span.start.offset)
                        .cloned()
                        .unwrap_or_else(|| (kept_imps.clone(), 0));
                    let passed: Vec<(usize, implicits::ImplicitParam)> =
                        all_imps.iter().cloned().enumerate().collect();
                    return self.lower_kept_fn_closure(
                        nm,
                        &kept_imps,
                        &all_imps,
                        &passed,
                        Vec::new(),
                        None,
                        &[],
                        exp_ar,
                        None,
                        None,
                        Some(var(v)),
                        env,
                        scope,
                    );
                }
                if let Some((imps, exp_ar)) = self
                    .decisions
                    .local_val_implicits
                    .get(&nm.span.start.offset)
                    .cloned()
                {
                    let passed: Vec<(usize, implicits::ImplicitParam)> =
                        imps.iter().cloned().enumerate().collect();
                    let (imp_exprs, lets) = self.lower_passed_implicits(
                        nm,
                        &passed,
                        &imps,
                        None,
                        &[],
                        &mut [],
                        env,
                        scope,
                    )?;
                    let wrap = |e: FrontendExpr| {
                        lets.into_iter()
                            .rev()
                            .fold(e, |body, (vn, rhs)| let_in(vn, rhs, body))
                    };
                    if exp_ar > 0 {
                        let mut cscope = BTreeSet::new();
                        let fv = self.fresh.fresh("_vf");
                        cscope.insert(fv.clone());
                        let mut cap_binds = Vec::with_capacity(imp_exprs.len());
                        let mut cargs = Vec::with_capacity(imp_exprs.len() + exp_ar);
                        for ge in imp_exprs {
                            let gv = self.fresh.fresh("_vg");
                            cscope.insert(gv.clone());
                            cargs.push(var(&gv));
                            cap_binds.push((gv, ge));
                        }
                        let ps: Vec<String> = (0..exp_ar)
                            .map(|i| self.fresh.fresh(&format!("_vp{i}")))
                            .collect();
                        cargs.extend(ps.iter().map(var));
                        let lam = self.lift_closure(ps, call_closure(var(&fv), cargs), &cscope);
                        let mut out = let_in(fv, var(v), lam);
                        for (gv, ge) in cap_binds.into_iter().rev() {
                            out = let_in(gv, ge, out);
                        }
                        return Ok(TypedExpr::scalar(wrap(out)));
                    }
                    let call = call_closure(var(v), imp_exprs);
                    let expr = if mode == IoMode::Run {
                        self.run_action(call)
                    } else {
                        call
                    };
                    return Ok(TypedExpr::scalar(wrap(expr)));
                }
                if mode == IoMode::Run {
                    TypedExpr::scalar(self.run_action(var(v)))
                } else {
                    TypedExpr {
                        expr: var(v),
                        is_float: *is_float,
                        is_str: false,
                    }
                }
            }
            Binding::LocalFn {
                sym,
                caps,
                arity,
                ret_float,
                returns_io,
            } => {
                let (passed_imps, all_imps, fn_ty) = self
                    .local_passed_implicits
                    .get(sym)
                    .cloned()
                    .unwrap_or_else(|| {
                        (
                            Vec::new(),
                            Vec::new(),
                            mimoid_lang_common::types::Ty::Undetermined,
                        )
                    });
                if let Some(kept_imps) = self
                    .decisions
                    .kept_fn_implicits
                    .get(&nm.span.start.offset)
                    .cloned()
                {
                    let caps_exprs: Vec<FrontendExpr> = caps.iter().map(var).collect();
                    return self.lower_kept_fn_closure(
                        nm,
                        &kept_imps,
                        &all_imps,
                        &passed_imps,
                        caps_exprs,
                        (!all_imps.is_empty()).then_some(&fn_ty),
                        &[],
                        *arity,
                        None,
                        Some((sym, *returns_io)),
                        None,
                        env,
                        scope,
                    );
                }
                let (imp_exprs, lets) = self.lower_passed_implicits(
                    nm,
                    &passed_imps,
                    &all_imps,
                    (!all_imps.is_empty()).then_some(&fn_ty),
                    &[],
                    &mut [],
                    env,
                    scope,
                )?;
                let mut prefix: Vec<FrontendExpr> = caps.iter().map(var).collect();
                prefix.extend(imp_exprs);
                let wrap = |e: FrontendExpr| {
                    lets.into_iter()
                        .rev()
                        .fold(e, |body, (v, rhs)| let_in(v, rhs, body))
                };
                if *arity == 0 {
                    if *returns_io {
                        match mode {
                            IoMode::Run => TypedExpr {
                                expr: wrap(app(sym, prefix)),
                                is_float: *ret_float,
                                is_str: false,
                            },
                            IoMode::Make => TypedExpr::scalar(wrap(self.wrap_io_call(sym, prefix))),
                        }
                    } else {
                        let e = app(sym, prefix);
                        if mode == IoMode::Run {
                            TypedExpr::scalar(wrap(self.run_action(e)))
                        } else {
                            TypedExpr {
                                expr: wrap(e),
                                is_float: *ret_float,
                                is_str: false,
                            }
                        }
                    }
                } else if !passed_imps.is_empty() {
                    TypedExpr::scalar(wrap(self.partial_app_io(
                        sym,
                        prefix,
                        Vec::new(),
                        *arity,
                        *returns_io,
                    )))
                } else {
                    TypedExpr::scalar(self.eta_closure_io(sym, caps.clone(), *arity, *returns_io))
                }
            }
            Binding::Erased(e) => return self.erased_value(nm, &clean_idr_name(nm), *e),
        })
    }

    fn run_action(&mut self, action: FrontendExpr) -> FrontendExpr {
        call_closure(action, vec![unit()])
    }

    fn wrap_io_call(&mut self, sym: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
        let vars: Vec<String> = (0..args.len())
            .map(|i| self.fresh.fresh(&format!("_ia{i}")))
            .collect();
        let call_args: Vec<FrontendExpr> = vars.iter().map(var).collect();
        let io = self.fresh.fresh("_io");
        let scope: BTreeSet<String> = vars.iter().cloned().collect();
        let mut expr = self.lift_closure(vec![io], app(sym, call_args), &scope);
        for (v, a) in vars.into_iter().zip(args).rev() {
            expr = let_in(v, a, expr);
        }
        expr
    }

    fn fn_returns_io(&self, sym: &str) -> bool {
        self.tables
            .fn_types
            .get(sym)
            .is_some_and(|f| check::declared_returns_io(&self.tables, f))
    }

    fn eta_closure(&mut self, sym: &str, caps: Vec<String>, arity: usize) -> FrontendExpr {
        self.eta_closure_io(sym, caps, arity, false)
    }

    fn eta_closure_io(
        &mut self,
        sym: &str,
        caps: Vec<String>,
        arity: usize,
        returns_io: bool,
    ) -> FrontendExpr {
        if caps.is_empty()
            && let Some(cached) = self.eta_cache.get(&(sym.to_owned(), returns_io))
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
        let body = if returns_io {
            let io = self.fresh.fresh("_io");
            let scope: BTreeSet<String> = full_params.iter().cloned().collect();
            self.lift_closure(vec![io], app(sym, call_args), &scope)
        } else {
            app(sym, call_args)
        };
        self.funcs.push(simple_fn(&eta, false, full_params, body));
        if caps.is_empty() {
            self.eta_cache
                .insert((sym.to_owned(), returns_io), eta.clone());
        }
        mimoid_lang_common::ir::closure(eta, caps.into_iter().map(var).collect())
    }

    fn partial_app(
        &mut self,
        sym: &str,
        supplied: Vec<FrontendExpr>,
        caps: Vec<String>,
        rem_arity: usize,
    ) -> FrontendExpr {
        self.partial_app_io(sym, supplied, caps, rem_arity, false)
    }

    fn partial_app_io(
        &mut self,
        sym: &str,
        supplied: Vec<FrontendExpr>,
        caps: Vec<String>,
        rem_arity: usize,
        returns_io: bool,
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
        let body = if returns_io {
            let io = self.fresh.fresh("_io");
            let scope: BTreeSet<String> = full_params.iter().cloned().collect();
            self.lift_closure(vec![io], app(sym, call_args), &scope)
        } else {
            app(sym, call_args)
        };
        self.funcs.push(simple_fn(&pap, false, full_params, body));
        let mut clo_caps: Vec<FrontendExpr> = caps.into_iter().map(var).collect();
        clo_caps.extend(sup_vars.iter().map(var));
        let mut res = mimoid_lang_common::ir::closure(pap, clo_caps);
        for (sv, se) in sup_vars.into_iter().zip(supplied).rev() {
            res = let_in(sv, se, res);
        }
        res
    }

    /// The first or the second part of a pair.
    fn pair_part(&mut self, first: bool, pair: FrontendExpr) -> FrontendExpr {
        // The checker did not say whether this is a pair or a dependent pair.
        let dpair = self.ctors.get_or_register("MkDPair", 2);
        let alts = vec![
            self.part_alt(first, TAG_TUPLE2, "_Tuple2"),
            self.part_alt(first, dpair, "MkDPair"),
        ];
        case_expr(pair, alts, None)
    }

    /// The part of `value`, which the constructor `ctor` made from two values.
    fn part_alt(&mut self, first: bool, tag: u32, ctor: &str) -> mimoid::frontend_ir::FrontendAlt {
        let (a, b) = (self.fresh.fresh("_a"), self.fresh.fresh("_b"));
        mimoid::frontend_ir::FrontendAlt {
            tag,
            ctor_name: ctor.to_owned(),
            body: var(if first { &a } else { &b }),
            bindings: vec![a, b],
        }
    }

    /// A tuple: `(a, b, c)` is the pair `(a, (b, c))`.
    fn build_tuple_expr(&mut self, fields: Vec<FrontendExpr>) -> FrontendExpr {
        fields
            .into_iter()
            .rev()
            .reduce(|rest, x| make_con(TAG_TUPLE2, "_Tuple2", vec![x, rest]))
            .unwrap_or_else(unit) // ADR 0307: `()`
    }

    fn build_tuple_pat(&mut self, pats: Vec<Pat>) -> Pat {
        pats.into_iter()
            .rev()
            .reduce(|rest, p| Pat::Con {
                ctor: "_Tuple2".to_owned(),
                tag: TAG_TUPLE2,
                args: vec![p, rest],
            })
            .unwrap_or(Pat::Wild) // ADR 0307: `()`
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

    fn ensure_rt_map(&mut self) -> String {
        let fnm = self.gen_sym("_rt_map");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(TAG_NIL, "Nil", Vec::new()),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: make_con(
                            TAG_CONS,
                            "Cons",
                            vec![
                                call_closure(var("_f"), vec![var("_h")]),
                                app(&fnm, vec![var("_f"), var("_t")]),
                            ],
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_f".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_list_append(&mut self) -> String {
        let fnm = self.gen_sym("_rt_list_append");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: var("_ys"),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: make_con(
                            TAG_CONS,
                            "Cons",
                            vec![var("_h"), app(&fnm, vec![var("_t"), var("_ys")])],
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_xs".to_owned(), "_ys".to_owned()],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_intersperse(&mut self) -> String {
        let fnm = self.gen_sym("_rt_intersperse");
        let go = self.gen_sym("_rt_intersperse_go");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(TAG_NIL, "Nil", Vec::new()),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: make_con(
                            TAG_CONS,
                            "Cons",
                            vec![var("_h"), app(&go, vec![var("_sep"), var("_t")])],
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_sep".to_owned(), "_xs".to_owned()],
                body,
            ));
            let go_body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(TAG_NIL, "Nil", Vec::new()),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: make_con(
                            TAG_CONS,
                            "Cons",
                            vec![
                                var("_sep"),
                                make_con(
                                    TAG_CONS,
                                    "Cons",
                                    vec![var("_h"), app(&go, vec![var("_sep"), var("_t")])],
                                ),
                            ],
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &go,
                false,
                vec!["_sep".to_owned(), "_xs".to_owned()],
                go_body,
            ));
        }
        fnm
    }

    fn ensure_rt_fish(&mut self) -> String {
        let fnm = self.gen_sym("_rt_fish");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let lin = self.ctors.get_or_register("Lin", 0);
            let snoc = self.ctors.get_or_register(":<", 2);
            let body = case_expr(
                var("_sx"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: lin,
                        ctor_name: "Lin".to_owned(),
                        bindings: Vec::new(),
                        body: var("_ys"),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: snoc,
                        ctor_name: ":<".to_owned(),
                        bindings: vec!["_s".to_owned(), "_x".to_owned()],
                        body: app(
                            &fnm,
                            vec![
                                var("_s"),
                                make_con(TAG_CONS, "Cons", vec![var("_x"), var("_ys")]),
                            ],
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_sx".to_owned(), "_ys".to_owned()],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_concat_str(&mut self) -> String {
        let fnm = self.gen_sym("_rt_concat_str");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: str_lit(""),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: prim(PrimOp::Append, vec![var("_h"), app(&fnm, vec![var("_t")])]),
                    },
                ],
                None,
            );
            self.funcs
                .push(simple_fn(&fnm, false, vec!["_xs".to_owned()], body));
        }
        fnm
    }

    fn ensure_rt_concat_list(&mut self) -> String {
        let fnm = self.gen_sym("_rt_concat_list");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let append = self.ensure_rt_list_append();
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(TAG_NIL, "Nil", Vec::new()),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: app(&append, vec![var("_h"), app(&fnm, vec![var("_t")])]),
                    },
                ],
                None,
            );
            self.funcs
                .push(simple_fn(&fnm, false, vec!["_xs".to_owned()], body));
        }
        fnm
    }

    fn ensure_rt_fin_to_nat(&mut self) -> String {
        let fnm = self.gen_sym("_rt_fin_to_nat");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let fz = self.ctors.get_or_register("FZ", 0);
            let fs = self.ctors.get_or_register("FS", 1);
            let body = case_expr(
                var("_k"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: fz,
                        ctor_name: "FZ".to_owned(),
                        bindings: Vec::new(),
                        body: var("_acc"),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: fs,
                        ctor_name: "FS".to_owned(),
                        bindings: vec!["_p".to_owned()],
                        body: app(
                            &fnm,
                            vec![
                                var("_p"),
                                exact::ex(PrimOp::Add, var("_acc"), exact::lit(1)),
                            ],
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_k".to_owned(), "_acc".to_owned()],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_elem_index(&mut self, is_vect: bool) -> String {
        let suffix = if is_vect { "fin" } else { "nat" };
        let fnm = self.gen_sym(&format!("_rt_elem_index_{suffix}"));
        let go = self.gen_sym(&format!("_rt_elem_index_{suffix}_go"));
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let (zero, step) = if is_vect {
                let fz = self.ctors.get_or_register("FZ", 0);
                let fs = self.ctors.get_or_register("FS", 1);
                (
                    make_con(fz, "FZ", Vec::new()),
                    make_con(fs, "FS", vec![var("_idx")]),
                )
            } else {
                (
                    exact::lit(0),
                    exact::ex(PrimOp::Add, var("_idx"), exact::lit(1)),
                )
            };
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_eq".to_owned(), "_x".to_owned(), "_xs".to_owned()],
                app(&go, vec![var("_eq"), var("_x"), var("_xs"), zero]),
            ));
            let found = make_con(TAG_JUST, "Just", vec![var("_idx")]);
            let next = app(&go, vec![var("_eq"), var("_x"), var("_t"), step]);
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: nothing(),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: if_else(
                            call_closure(var("_eq"), vec![var("_x"), var("_h")]),
                            found,
                            next,
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &go,
                false,
                vec![
                    "_eq".to_owned(),
                    "_x".to_owned(),
                    "_xs".to_owned(),
                    "_idx".to_owned(),
                ],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_sm_insert(&mut self) -> String {
        let fnm = self.gen_sym("_rt_sm_insert");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let body = case_expr(
                var("_m"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(
                            TAG_SM_NODE,
                            "_SMNode",
                            vec![
                                make_con(TAG_NIL, "Nil", Vec::new()),
                                var("_k"),
                                var("_v"),
                                make_con(TAG_NIL, "Nil", Vec::new()),
                            ],
                        ),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_SM_NODE,
                        ctor_name: "_SMNode".to_owned(),
                        bindings: vec![
                            "_l".to_owned(),
                            "_tk".to_owned(),
                            "_tv".to_owned(),
                            "_r".to_owned(),
                        ],
                        body: if_else(
                            prim(PrimOp::Lt, vec![var("_k"), var("_tk")]),
                            make_con(
                                TAG_SM_NODE,
                                "_SMNode",
                                vec![
                                    app(&fnm, vec![var("_k"), var("_v"), var("_l")]),
                                    var("_tk"),
                                    var("_tv"),
                                    var("_r"),
                                ],
                            ),
                            if_else(
                                prim(PrimOp::Gt, vec![var("_k"), var("_tk")]),
                                make_con(
                                    TAG_SM_NODE,
                                    "_SMNode",
                                    vec![
                                        var("_l"),
                                        var("_tk"),
                                        var("_tv"),
                                        app(&fnm, vec![var("_k"), var("_v"), var("_r")]),
                                    ],
                                ),
                                make_con(
                                    TAG_SM_NODE,
                                    "_SMNode",
                                    vec![var("_l"), var("_k"), var("_v"), var("_r")],
                                ),
                            ),
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_k".to_owned(), "_v".to_owned(), "_m".to_owned()],
                body,
            ));
        }
        fnm
    }

    /// The number of the elements of a `List`, added to `_n`.
    fn ensure_rt_length(&mut self) -> String {
        let fnm = self.gen_sym("_rt_length");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let more = prim(PrimOp::Add, vec![var("_n"), int(1)]);
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: var("_n"),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: app(&fnm, vec![var("_t"), more]),
                    },
                ],
                None,
            );
            let params = vec!["_xs".to_owned(), "_n".to_owned()];
            self.funcs.push(simple_fn(&fnm, false, params, body));
        }
        fnm
    }

    fn ensure_rt_foldl(&mut self) -> String {
        let fnm = self.gen_sym("_rt_foldl");
        if self.rt_emitted.borrow_mut().insert(fnm.clone()) {
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: var("_acc"),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: app(
                            &fnm,
                            vec![
                                var("_f"),
                                call_closure(var("_f"), vec![var("_acc"), var("_h")]),
                                var("_t"),
                            ],
                        ),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_SM_NODE,
                        ctor_name: "_SMNode".to_owned(),
                        bindings: vec![
                            "_l".to_owned(),
                            "_tk".to_owned(),
                            "_tv".to_owned(),
                            "_r".to_owned(),
                        ],
                        body: let_in(
                            "_a1",
                            app(&fnm, vec![var("_f"), var("_acc"), var("_l")]),
                            let_in(
                                "_a2",
                                call_closure(var("_f"), vec![var("_a1"), var("_tv")]),
                                app(&fnm, vec![var("_f"), var("_a2"), var("_r")]),
                            ),
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_f".to_owned(), "_acc".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_terminal(&mut self) -> String {
        let body_fn = self.gen_sym("_rt_term_fn");
        let wrap_fn = self.gen_sym("_rt_terminal");
        if self.rt_emitted.borrow_mut().insert(wrap_fn.clone()) {
            // body_fn(pred, toks) -> case toks of Nil -> Left 0; Cons(hd, tl) -> let tok = unwrap(hd) in case pred(tok) of Just v => Right (v, tl); Nothing => Left 0
            let tok_v = "_raw_tok".to_owned();
            let unwrap_e = case_expr(
                var("_hd"),
                vec![mimoid::frontend_ir::FrontendAlt {
                    tag: self.ctors.get_or_register("MkBounded", 3),
                    ctor_name: "MkBounded".to_owned(),
                    bindings: vec!["_val".to_owned(), "_e".to_owned(), "_b".to_owned()],
                    body: var("_val"),
                }],
                Some(var("_hd")),
            );
            let body = case_expr(
                var("_toks"),
                vec![mimoid::frontend_ir::FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_hd".to_owned(), "_tl".to_owned()],
                    body: let_in(
                        &tok_v,
                        unwrap_e,
                        case_expr(
                            call_closure(var("_pred"), vec![var(&tok_v)]),
                            vec![mimoid::frontend_ir::FrontendAlt {
                                tag: TAG_JUST,
                                ctor_name: "Just".to_owned(),
                                bindings: vec!["_pv".to_owned()],
                                body: make_con(
                                    TAG_RIGHT,
                                    "Right",
                                    vec![make_con(
                                        TAG_TUPLE2,
                                        "_Tuple2",
                                        vec![var("_pv"), var("_tl")],
                                    )],
                                ),
                            }],
                            Some(make_con(TAG_LEFT, "Left", vec![int(0)])),
                        ),
                    ),
                }],
                Some(make_con(TAG_LEFT, "Left", vec![int(0)])),
            );
            self.funcs.push(simple_fn(
                &body_fn,
                false,
                vec!["_pred".to_owned(), "_toks".to_owned()],
                body,
            ));
            self.funcs.push(simple_fn(
                &wrap_fn,
                false,
                vec!["_pred".to_owned()],
                mimoid_lang_common::ir::closure(&body_fn, vec![var("_pred")]),
            ));
        }
        wrap_fn
    }

    fn ensure_rt_many(&mut self) -> String {
        let go_fn = self.gen_sym("_rt_many_go");
        let body_fn = self.gen_sym("_rt_many_fn");
        let wrap_fn = self.gen_sym("_rt_many");
        if self.rt_emitted.borrow_mut().insert(wrap_fn.clone()) {
            let rev_fn = self.gen_sym("_rt_rev");
            let rev_body = case_expr(
                var("_xs"),
                vec![mimoid::frontend_ir::FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: app(
                        &rev_fn,
                        vec![
                            var("_t"),
                            make_con(TAG_CONS, "Cons", vec![var("_h"), var("_acc")]),
                        ],
                    ),
                }],
                Some(var("_acc")),
            );
            self.funcs.push(simple_fn(
                &rev_fn,
                false,
                vec!["_xs".to_owned(), "_acc".to_owned()],
                rev_body,
            ));

            let go_body = case_expr(
                call_closure(var("_p"), vec![var("_toks")]),
                vec![mimoid::frontend_ir::FrontendAlt {
                    tag: TAG_RIGHT,
                    ctor_name: "Right".to_owned(),
                    bindings: vec!["_pair".to_owned()],
                    body: case_expr(
                        var("_pair"),
                        vec![mimoid::frontend_ir::FrontendAlt {
                            tag: TAG_TUPLE2,
                            ctor_name: "_Tuple2".to_owned(),
                            bindings: vec!["_v".to_owned(), "_st2".to_owned()],
                            body: app(
                                &go_fn,
                                vec![
                                    var("_p"),
                                    var("_st2"),
                                    make_con(TAG_CONS, "Cons", vec![var("_v"), var("_acc")]),
                                ],
                            ),
                        }],
                        None,
                    ),
                }],
                Some(make_con(
                    TAG_RIGHT,
                    "Right",
                    vec![make_con(
                        TAG_TUPLE2,
                        "_Tuple2",
                        vec![
                            app(
                                &rev_fn,
                                vec![var("_acc"), make_con(TAG_NIL, "Nil", Vec::new())],
                            ),
                            var("_toks"),
                        ],
                    )],
                )),
            );
            self.funcs.push(simple_fn(
                &go_fn,
                false,
                vec!["_p".to_owned(), "_toks".to_owned(), "_acc".to_owned()],
                go_body,
            ));
            self.funcs.push(simple_fn(
                &body_fn,
                false,
                vec!["_p".to_owned(), "_toks".to_owned()],
                app(
                    &go_fn,
                    vec![
                        var("_p"),
                        var("_toks"),
                        make_con(TAG_NIL, "Nil", Vec::new()),
                    ],
                ),
            ));
            self.funcs.push(simple_fn(
                &wrap_fn,
                false,
                vec!["_p".to_owned()],
                mimoid_lang_common::ir::closure(&body_fn, vec![var("_p")]),
            ));
        }
        wrap_fn
    }

    fn ensure_rt_alt(&mut self) -> String {
        let body_fn = self.gen_sym("_rt_alt_fn");
        let wrap_fn = self.gen_sym("_rt_alt");
        if self.rt_emitted.borrow_mut().insert(wrap_fn.clone()) {
            let body = let_in(
                "_res",
                call_closure(var("_p"), vec![var("_toks")]),
                case_expr(
                    var("_res"),
                    vec![mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_RIGHT,
                        ctor_name: "Right".to_owned(),
                        bindings: vec!["_ok".to_owned()],
                        body: var("_res"),
                    }],
                    Some(call_closure(var("_q"), vec![var("_toks")])),
                ),
            );
            self.funcs.push(simple_fn(
                &body_fn,
                false,
                vec!["_p".to_owned(), "_q".to_owned(), "_toks".to_owned()],
                body,
            ));
            self.funcs.push(simple_fn(
                &wrap_fn,
                false,
                vec!["_p".to_owned(), "_q".to_owned()],
                mimoid_lang_common::ir::closure(&body_fn, vec![var("_p"), var("_q")]),
            ));
        }
        wrap_fn
    }
}

fn successor(n: FrontendExpr) -> FrontendExpr {
    exact::ex(PrimOp::Add, n, exact::lit(1))
}

/// `e` as a value of the type `ty`.
fn with_prim(ty: Option<check::Prim>, e: TypedExpr) -> TypedExpr {
    match ty {
        Some(check::Prim::Double) => TypedExpr::float(e.expr),
        Some(check::Prim::String) => TypedExpr::text(e.expr),
        _ => e,
    }
}

/// Top-level declarations with the module or `namespace` each belongs to.
type TopDecls<'a> = Vec<(ModulePath, &'a CstNode)>;

/// The declarations of a block (see `collect_top_decls_with_blocks`), without their blocks.
fn collect_top_decls_flattened<'a>(
    node: &'a CstNode,
    module: &ModulePath,
) -> Result<Vec<(ModulePath, &'a CstNode)>, String> {
    Ok(collect_top_decls_with_blocks(node, module)?.0)
}

/// Collect the declarations of a block in source order with the module or `namespace` each
/// belongs to, flattening `mutual` and descending into `namespace N` with `N` appended to
/// the path (ADR 0056), and into `parameters` and `using` blocks, with the blocks around
/// each declaration in one (ADR 0062). Fails on the first declaration that is neither
/// lowered nor no-code (ADR 0051), or that cannot stand inside a block.
fn collect_top_decls_with_blocks<'a>(
    node: &'a CstNode,
    module: &ModulePath,
) -> Result<(TopDecls<'a>, blocks::BlockMap), String> {
    let mut out = Vec::new();
    let mut chains = blocks::BlockMap::new();
    collect_td_rec(node, module, &[], &mut out, &mut chains)?;
    Ok((out, chains))
}

fn collect_td_rec<'a>(
    node: &'a CstNode,
    ns: &ModulePath,
    chain: &[&'a CstNode],
    out: &mut Vec<(ModulePath, &'a CstNode)>,
    chains: &mut blocks::BlockMap,
) -> Result<(), String> {
    if node.kind == "TopDecl" {
        if let Some(md) = node.child_rule("MutualDecls")
            && let Some(mb) = md.child_rule("MutualBody")
        {
            for ch in &mb.children {
                collect_td_rec(ch, ns, chain, out, chains)?;
            }
            return Ok(());
        }
        if let Some(body) = node
            .child_rule("ParamDecls")
            .and_then(|d| d.child_rule("ParamBody"))
            .or_else(|| {
                node.child_rule("UsingDecls")
                    .and_then(|d| d.child_rule("UsingBody"))
            })
        {
            let mut inner = chain.to_vec();
            inner.push(body);
            if let Some(blk) = body.child_rule("NonEmptyBlockAfter") {
                collect_td_rec(blk, ns, &inner, out, chains)?;
            }
            return Ok(());
        }
        if let Some(body) = node
            .child_rule("NamespaceDecl")
            .and_then(|nd| nd.child_rule("NamespaceBody"))
            && let Some(nid) = body.child_rule("NamespaceId")
        {
            let inner = ModulePath(
                ns.0.iter()
                    .cloned()
                    .chain(ModulePath::from_dotted(nid.collect_text().trim()).0)
                    .collect(),
            );
            for ch in body.children.iter().filter(|c| c.kind != "NamespaceId") {
                collect_td_rec(ch, &inner, chain, out, chains)?;
            }
            return Ok(());
        }
        if chain.is_empty() {
            check_top_decl(node)?;
        } else {
            if let Some(decl) = node.children.iter().find(|c| !c.is_token)
                && !blocks::allowed_in_block(decl)
            {
                return Err(unsupported_declaration(decl));
            }
            chains.insert(
                node.span.start.offset,
                chain.iter().map(|b| (*b).clone()).collect(),
            );
        }
        out.push((ns.clone(), node));
        return Ok(());
    }
    for ch in &node.children {
        if !matches!(ch.kind.as_str(), "WhereBlock" | "Let" | "DoBlock") {
            collect_td_rec(ch, ns, chain, out, chains)?;
        }
    }
    Ok(())
}

/// Classify one `TopDecl` (ADR 0051).
/// Lowered: definitions whose head can be read. No-code: `data` (registered), type
/// declarations, directives (`%default`, `%builtin`, `%cg`, ...), fixity declarations,
/// `failing` blocks, and interfaces without default implementations.
/// Everything else is an unsupported declaration.
fn check_top_decl(td: &CstNode) -> Result<(), String> {
    let Some(decl) = td.children.iter().find(|c| !c.is_token) else {
        return Ok(());
    };
    match decl.kind.as_str() {
        "Definition" if extract_clause_lhs(decl, &tables::FixityMap::default()).is_some() => Ok(()),
        "DataDecl" | "LocalClaim" | "Directive" | "FixDecl" | "FailDecls" | "BuiltinDecl"
        | "CgDirectiveDecl" | "TransformDecl" => Ok(()),
        "RunElabDecl" if tables::parse_run_elab_derive(decl).is_some() => Ok(()),
        "IfaceDecl" if !tables::unsupported_iface(decl) => Ok(()),
        "RecordDecl" if !tables::unsupported_record(decl) => Ok(()),
        "ImplDecl" => Ok(()),
        _ => Err(unsupported_declaration(decl)),
    }
}

fn extract_let_fn_head(lhs_e: &CstNode) -> Option<(String, Vec<String>)> {
    let oe = lhs_e.child_rule("OpExpr")?;
    let oeb = oe.child_rule("OpExprBase")?;
    let ae = oeb.child_rule("AppExpr")?;
    let arg_nodes = ae.child_rules("ArgExpr");
    if arg_nodes.is_empty() {
        return None;
    }
    let se = ae.child_rule("SimpleExpr")?;
    let head = se
        .child_rule("SimplerExpr")
        .and_then(|s| s.child_rule("Atom"))
        .and_then(|a| a.child_rule("Name"))
        .map(clean_idr_name)?;
    if head.starts_with(|c: char| c.is_uppercase()) || head.starts_with(':') {
        return None;
    }
    let args = arg_nodes
        .into_iter()
        .map(|an| {
            an.child_rule("SimpleExpr")
                .map(|ase| ase.collect_text().trim().to_owned())
                .unwrap_or_else(|| "_".to_owned())
        })
        .collect();
    Some((head, args))
}

pub(super) enum OpTree<'n> {
    Atom(&'n CstNode),
    /// `op operand` with a prefix operator, such as the minus sign. `node` is the form that starts
    /// with it.
    Prefix {
        node: &'n CstNode,
        op: &'n CstNode,
        operand: Box<OpTree<'n>>,
    },
    BinOp {
        op: String,
        op_node: &'n CstNode,
        lhs: Box<OpTree<'n>>,
        rhs: Box<OpTree<'n>>,
    },
}

/// The precedence of the prefix operator `op`, as [`tables::op_fixity`] counts it.
fn prefix_fixity(fixities: &tables::FixityMap, op: &CstNode) -> u8 {
    let op = op.collect_text();
    let op = op.trim().trim_matches('`').trim();
    fixities.prefix.get(op).map_or(11, |p| p.saturating_add(1))
}

/// A value of an operator chain, with the prefix operators before it as `(node, op)`.
type SignedAtom<'n> = (Vec<(&'n CstNode, &'n CstNode)>, &'n CstNode);

/// The parts of an operator chain. A minus sign stands before one value, so the grammar's `- (a + b)`
/// of `- a + b` is taken apart here.
#[derive(Default)]
struct OpChain<'n> {
    atoms: Vec<SignedAtom<'n>>,
    ops: Vec<(String, &'n CstNode)>,
}

/// The prefix operator that `node` starts with, and the expression after it.
fn prefixed(node: &CstNode) -> Option<(&CstNode, &CstNode)> {
    Some((node.child_rule("IOperator")?, node.child_rule("Expr")?))
}

/// The minus sign that `node` starts with, and the expression after it.
pub(super) fn negated(node: &CstNode) -> Option<(&CstNode, &CstNode)> {
    let op = node.child_rule("IOperator")?;
    (op.collect_text().trim() == "-")
        .then(|| Some((op, node.child_rule("Expr")?)))
        .flatten()
}

impl<'n> OpChain<'n> {
    fn push_expr(
        &mut self,
        mut signs: Vec<(&'n CstNode, &'n CstNode)>,
        e: &'n CstNode,
    ) -> Option<()> {
        let chain = e
            .child_rule("OpExpr")
            .and_then(|oe| oe.child_rule("OpExprBase"));
        let Some(oeb) = chain else {
            self.atoms.push((signs, e));
            return Some(());
        };
        let ae = oeb.child_rule("AppExpr")?;
        match prefixed(ae) {
            Some((op, inner)) => {
                signs.push((ae, op));
                self.push_expr(signs, inner)?;
            }
            None => self.atoms.push((signs, ae)),
        }
        self.push_tail(oeb)
    }

    fn push_tail(&mut self, oeb: &'n CstNode) -> Option<()> {
        let Some(tail) = oeb.child_rule("OpTail") else {
            return Some(());
        };
        if let Some(next_oeb) = tail.child_rule("OpExprBase") {
            self.ops.push(("=".to_owned(), tail));
            self.push_base(next_oeb)?;
        } else if let Some(te) = tail.child_rule("TypeExpr") {
            self.ops.push(("$".to_owned(), tail));
            self.atoms.push((Vec::new(), te));
        } else if let Some(iop) = tail.child_rule("IOperator")
            && let Some(e) = tail.child_rule("Expr")
        {
            let mut op = iop.collect_text().trim().to_owned();
            if let Some(inner) = op.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
                op = inner.trim().to_owned();
            }
            self.ops.push((op, iop));
            self.push_expr(Vec::new(), e)?;
        }
        Some(())
    }

    fn push_base(&mut self, oeb: &'n CstNode) -> Option<()> {
        let ae = oeb.child_rule("AppExpr")?;
        match prefixed(ae) {
            Some((op, inner)) => self.push_expr(vec![(ae, op)], inner)?,
            None => self.atoms.push((Vec::new(), ae)),
        }
        self.push_tail(oeb)
    }

    fn fold(self, fixities: &tables::FixityMap) -> OpTree<'n> {
        let mut atoms = self.atoms.into_iter();
        let first = atoms.next().expect("a chain has a value");
        let mut folder = OpFolder {
            ops: self.ops.into_iter().peekable(),
            atoms,
            fixities,
        };
        let lhs = folder.signed(first);
        folder.infix(lhs, 1)
    }
}

struct OpFolder<'n, 'f> {
    ops: std::iter::Peekable<std::vec::IntoIter<(String, &'n CstNode)>>,
    atoms: std::vec::IntoIter<SignedAtom<'n>>,
    fixities: &'f tables::FixityMap,
}

impl<'n> OpFolder<'n, '_> {
    /// `atom` with its prefix operators, each of which takes the operators that bind tighter.
    fn signed(&mut self, (signs, atom): SignedAtom<'n>) -> OpTree<'n> {
        let mut tree = OpTree::Atom(atom);
        for (node, op) in signs.into_iter().rev() {
            let operand = self.infix(tree, prefix_fixity(self.fixities, op) + 1);
            tree = OpTree::Prefix {
                node,
                op,
                operand: Box::new(operand),
            };
        }
        tree
    }

    fn infix(&mut self, mut lhs: OpTree<'n>, min_prec: u8) -> OpTree<'n> {
        while let Some((op, _)) = self.ops.peek() {
            let (prec, right_assoc) = tables::op_fixity(self.fixities, op);
            if prec < min_prec {
                break;
            }
            let (op, op_node) = self.ops.next().expect("peeked");
            let atom = self.atoms.next().expect("a value follows an operator");
            let rhs = self.signed(atom);
            let rhs = self.infix(rhs, if right_assoc { prec } else { prec + 1 });
            lhs = OpTree::BinOp {
                op,
                op_node,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        lhs
    }
}

pub(super) fn split_op_expr_base<'n>(
    oeb: &'n CstNode,
    fixities: &tables::FixityMap,
) -> Option<OpTree<'n>> {
    let mut chain = OpChain::default();
    chain.push_base(oeb)?;
    Some(chain.fold(fixities))
}

/// The integer that is the whole of the operand of a minus sign.
pub(super) fn negative_literal<'n>(operand: &OpTree<'n>) -> Option<&'n CstNode> {
    match operand {
        OpTree::Atom(n) => number::whole_literal(n),
        _ => None,
    }
}

/// The chain of `node`, a form that starts with the prefix operator `op` before `e`.
pub(super) fn split_prefix<'n>(
    node: &'n CstNode,
    (op, e): (&'n CstNode, &'n CstNode),
    fixities: &tables::FixityMap,
) -> Option<OpTree<'n>> {
    let mut chain = OpChain::default();
    chain.push_expr(vec![(node, op)], e)?;
    Some(chain.fold(fixities))
}

pub(super) enum ClauseArg<'n> {
    Node(&'n CstNode),
    Infix {
        op: String,
        op_node: &'n CstNode,
        lhs: Box<ClauseArg<'n>>,
        rhs: Box<ClauseArg<'n>>,
    },
    Brace(&'n CstNode),
}

pub(super) struct ClauseLhs<'n> {
    pub head: String,
    pub args: Vec<ClauseArg<'n>>,
}

impl<'n> ClauseLhs<'n> {
    pub fn explicit_arity(&self) -> usize {
        self.args
            .iter()
            .filter(|a| !matches!(a, ClauseArg::Brace(_)))
            .count()
    }
}

fn op_tree_to_clause_arg<'n>(tree: OpTree<'n>) -> Option<ClauseArg<'n>> {
    Some(match tree {
        OpTree::Atom(n) => ClauseArg::Node(n),
        // The node also holds the operators after the operand.
        OpTree::Prefix { node, operand, .. } => match *operand {
            OpTree::Atom(n)
                if negated(node)?.1.collect_text().trim() == n.collect_text().trim() =>
            {
                ClauseArg::Node(node)
            }
            _ => return None,
        },
        OpTree::BinOp {
            op,
            op_node,
            lhs,
            rhs,
        } => ClauseArg::Infix {
            op,
            op_node,
            lhs: Box::new(op_tree_to_clause_arg(*lhs)?),
            rhs: Box::new(op_tree_to_clause_arg(*rhs)?),
        },
    })
}

fn unwrap_bracketed_infix<'n>(
    se: &'n CstNode,
    fixities: &tables::FixityMap,
) -> Option<(String, ClauseArg<'n>, ClauseArg<'n>)> {
    let mut cur = se.child_rule("SimplerExpr")?.child_rule("BracketedExpr")?;
    loop {
        if cur
            .child_rule("Tuple")
            .is_some_and(|t| t.child_rule("NonEmptyTuple").is_some())
            || cur.child_rule("NonEmptyTuple").is_some()
            || cur.child_rule("IOperator").is_some()
        {
            return None;
        }
        let tes = cur.child_rules("TypeExpr");
        if tes.len() != 1 {
            return None;
        }
        let oeb = tes[0]
            .child_rule("Expr")?
            .child_rule("OpExpr")?
            .child_rule("OpExprBase")?;
        if oeb.child_rule("OpTail").is_some() {
            let OpTree::BinOp { op, lhs, rhs, .. } = split_op_expr_base(oeb, fixities)? else {
                return None;
            };
            return Some((
                op,
                op_tree_to_clause_arg(*lhs)?,
                op_tree_to_clause_arg(*rhs)?,
            ));
        }
        let ae = oeb.child_rule("AppExpr")?;
        if !ae.child_rules("ArgExpr").is_empty() {
            return None;
        }
        cur = ae
            .child_rule("SimpleExpr")?
            .child_rule("SimplerExpr")?
            .child_rule("BracketedExpr")?;
    }
}

pub(super) fn extract_clause_lhs_from_ca<'n>(
    ca: &'n CstNode,
    fixities: &tables::FixityMap,
) -> Option<ClauseLhs<'n>> {
    let oe = ca.child_rule("OpExpr")?;
    let oeb = oe.child_rule("OpExprBase")?;
    if oeb.child_rule("OpTail").is_some() {
        let OpTree::BinOp { op, lhs, rhs, .. } = split_op_expr_base(oeb, fixities)? else {
            return None;
        };
        if op == "$" {
            let mut cl = op_tree_to_clause_lhs(*lhs)?;
            cl.args.push(op_tree_to_clause_arg(*rhs)?);
            return Some(cl);
        }
        return Some(ClauseLhs {
            head: op,
            args: vec![op_tree_to_clause_arg(*lhs)?, op_tree_to_clause_arg(*rhs)?],
        });
    }
    let ae = oeb.child_rule("AppExpr")?;
    let se = ae.child_rule("SimpleExpr")?;
    let mut args = Vec::new();
    let head = if let Some(last_pp) = se.child_rules("PostfixProj").into_iter().last() {
        let sre = se.child_rule("SimplerExpr")?;
        args.push(ClauseArg::Node(sre));
        last_pp.collect_text().trim().to_owned()
    } else if let Some((op, l, r)) = unwrap_bracketed_infix(se, fixities) {
        args.push(l);
        args.push(r);
        op
    } else {
        se.child_rule("SimplerExpr")?
            .child_rule("Atom")?
            .child_rule("Name")
            .map(clean_idr_name)?
    };
    for an in ae.child_rules("ArgExpr") {
        if let Some(ba) = an.child_rule("BraceArgs") {
            args.push(ClauseArg::Brace(ba));
        } else if let Some(ase) = an.child_rule("SimpleExpr") {
            args.push(ClauseArg::Node(ase));
        }
    }
    Some(ClauseLhs { head, args })
}

fn op_tree_to_clause_lhs<'n>(tree: OpTree<'n>) -> Option<ClauseLhs<'n>> {
    match tree {
        OpTree::BinOp { op, lhs, rhs, .. } if op == "$" => {
            let mut cl = op_tree_to_clause_lhs(*lhs)?;
            cl.args.push(op_tree_to_clause_arg(*rhs)?);
            Some(cl)
        }
        OpTree::BinOp { op, lhs, rhs, .. } => Some(ClauseLhs {
            head: op,
            args: vec![op_tree_to_clause_arg(*lhs)?, op_tree_to_clause_arg(*rhs)?],
        }),
        OpTree::Prefix { .. } => None,
        OpTree::Atom(ae) => {
            let se = ae.child_rule("SimpleExpr")?;
            let mut args = Vec::new();
            let head = se
                .child_rule("SimplerExpr")?
                .child_rule("Atom")?
                .child_rule("Name")
                .map(clean_idr_name)?;
            for an in ae.child_rules("ArgExpr") {
                if let Some(ba) = an.child_rule("BraceArgs") {
                    args.push(ClauseArg::Brace(ba));
                } else if let Some(ase) = an.child_rule("SimpleExpr") {
                    args.push(ClauseArg::Node(ase));
                }
            }
            Some(ClauseLhs { head, args })
        }
    }
}

pub(super) fn extract_clause_lhs<'n>(
    def: &'n CstNode,
    fixities: &tables::FixityMap,
) -> Option<ClauseLhs<'n>> {
    extract_clause_lhs_from_ca(def.child_rule("ClauseAt")?, fixities)
}

fn split_top_level_arrows(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => depth = depth.saturating_sub(1),
            b'-' if depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'>' => {
                parts.push(s[start..i].trim());
                i += 2;
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(s[start..].trim());
    parts
}

fn parse_fn_sig(te: Option<&CstNode>) -> FnSig {
    let Some(t) = te else {
        return FnSig::default();
    };
    let raw_txt = t.collect_text();
    let is_grammar = raw_txt.contains("Grammar");
    let parts = split_top_level_arrows(&raw_txt);
    let param_is_float = if parts.len() > 1 {
        parts[..parts.len() - 1]
            .iter()
            .map(|p| p.trim().contains("Double"))
            .collect()
    } else {
        Vec::new()
    };
    let ret_is_float = parts.last().is_some_and(|p| p.trim() == "Double");
    FnSig {
        param_is_float,
        ret_is_float,
        is_grammar,
        ty: None,
        zero: false,
    }
}

fn is_fat_arrow(n: &CstNode) -> bool {
    n.child_rule("BindSymbol")
        .is_some_and(|b| b.collect_text().trim() == "=>")
}

/// The number of explicit arguments of a constructor whose type is `te`: the arrows of the
/// arguments themselves and the implicit arguments do not count.
fn count_explicit_args(te: Option<&CstNode>) -> usize {
    let Some(te) = te else {
        return 0;
    };
    let rest = |n: &CstNode| count_explicit_args(n.child_rule("TypeExpr"));
    if let Some(binder) = te.child_rule("Binder") {
        let Some(pi) = binder.children.iter().find(|c| !c.is_token) else {
            return 0;
        };
        let names = match pi.child_rule("PiBindListName") {
            Some(b) if pi.kind == "ExplicitPi" && !is_fat_arrow(pi) => {
                b.child_rules("BinderName").len()
            }
            _ => 0,
        };
        return names + rest(pi);
    }
    if te.child_rule("TypeExpr").is_some() {
        return usize::from(!is_fat_arrow(te)) + rest(te);
    }
    // `(A -> P)` is the same type as `A -> P`.
    let text = te.collect_text();
    te.find_first("BracketedExpr")
        .filter(|b| b.collect_text().trim() == text.trim() && b.child_rules("TypeExpr").len() == 1)
        .map_or(0, rest)
}

fn clean_idr_name(nm: &CstNode) -> String {
    let t = nm.collect_text();
    let tr = t.trim();
    if tr.starts_with('(') && tr.ends_with(')') {
        tr[1..tr.len() - 1].trim().to_owned()
    } else if let Some((q, op_p)) = tr.split_once(".(")
        && let Some(op) = op_p.strip_suffix(')')
    {
        format!("{}.{}", q.trim(), op.trim())
    } else {
        tr.to_owned()
    }
}

pub(super) fn parse_idr_int(s: &str) -> Result<i64, String> {
    let clean: String = s.trim().chars().filter(|ch| *ch != '_').collect();
    let (radix, digits) = if let Some(d) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        (16, d)
    } else if let Some(d) = clean
        .strip_prefix("0o")
        .or_else(|| clean.strip_prefix("0O"))
    {
        (8, d)
    } else if let Some(d) = clean
        .strip_prefix("0b")
        .or_else(|| clean.strip_prefix("0B"))
    {
        (2, d)
    } else {
        (10, clean.as_str())
    };
    let v = u64::from_str_radix(digits, radix).map_err(|e| format!("bad Idris int '{s}': {e}"))?;
    Ok(v as i64)
}

fn lower_idr_constant(c: &CstNode) -> Result<TypedExpr, String> {
    if let Some(tok) = find_token_kind(c, "CharTok") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        let code = escape::single(&escape::idris(inner, 0));
        return Ok(TypedExpr::scalar(int(
            code.map_err(|e| escape::at(tok, &e))?
        )));
    }
    if let Some(tok) = find_token_kind(c, "NumberTok") {
        let s = tok.text.trim();
        let v: f64 = s
            .parse()
            .map_err(|e| format!("bad Idris float '{s}': {e}"))?;
        return Ok(TypedExpr::float(float_lit(v)));
    }
    if c.child_rule("PrimType").is_some() {
        // A primitive type, which has no value at run time.
        return Ok(TypedExpr::scalar(unit())); // ADR 0307: a type
    }
    Err(unsupported_literal(c))
}

/// The alternative of `n` that an error names: its first child, if that is a rule.
fn form(n: &CstNode) -> &CstNode {
    n.children.first().filter(|c| !c.is_token).unwrap_or(n)
}

/// The list literal in `sre`, unless it is a range, a comprehension or a `[>` literal.
fn plain_list(sre: &CstNode) -> Option<&CstNode> {
    sre.child_rule("ListExpr").filter(|le| {
        sre.child_rule("LBrackGt").is_none()
            && !le.has_token("..")
            && le.child_rule("DoAct").is_none()
    })
}

/// The word that a `LazyExpr` starts with.
fn lazy_word(le: &CstNode) -> &'static str {
    let text = le.collect_text();
    ["Lazy", "Inf", "Delay", "Force"]
        .into_iter()
        .find(|w| text.trim_start().starts_with(w))
        .unwrap_or_default()
}

/// The part of `(...)` that has no lowering: a dependent pair, a projection section or a tuple
/// that leaves out an element.
fn unread_bracket(be: &CstNode) -> Option<&CstNode> {
    if be.has_token("**") || be.child_rule("PostfixProj").is_some() {
        return Some(be);
    }
    let net = be
        .child_rule("Tuple")
        .and_then(|t| t.child_rule("NonEmptyTuple"))
        .or_else(|| be.child_rule("NonEmptyTuple"))?;
    let given = net.child_rules("TypeExpr").len();
    let commas = net.child_rules("Comma").len();
    (given < commas || be.child_rule("TypeExpr").is_none()).then_some(net)
}

fn is_io_builtin(raw: &str) -> bool {
    matches!(
        raw,
        "putStrLn"
            | "putStr"
            | "printLn"
            | "print"
            | "pure"
            | "primIO"
            | "fromPrim"
            | "newIORef"
            | "readIORef"
            | "writeIORef"
            | "modifyIORef"
            | "newArray"
            | "readArray"
            | "writeArray"
            | "newBuffer"
            | "setBits8"
            | "getBits8"
    )
}

/// The number of arguments of a name of the prelude whose lowering is the same for every type.
fn plain_arity(raw: &str) -> Option<usize> {
    Some(match raw {
        "putStrLn"
        | "putStr"
        | "sqrt"
        | "prim__doubleSqrt"
        | "floor"
        | "prim__doubleFloor"
        | "ceiling"
        | "prim__doubleCeiling"
        | "not"
        | "isSpace"
        | "isDigit"
        | "id"
        | "void"
        | "pure"
        | "concat"
        | "fastConcat"
        | "showArg"
        | "believe_me"
        | "weakenNeutral"
        | "uninhabited"
        | "absurd"
        | "absurdity"
        | "irrelevantEq"
        | "primIO"
        | "unsafePerformIO"
        | "fromPrim"
        | "fromList"
        | "fst"
        | "snd"
        | "newIORef"
        | "readIORef"
        | "newArray"
        | "newBuffer" => 1,
        "abs" | "negate" | "interpolate" | "delay" | "force" | "finToNat" | "finToInteger"
        | "integerToNat" => 1,
        "the" | "const" | "cong" | "minus" | "showParens" | "intersperse" | "elemIndex" | "map"
        | "pow" | "prim__doublePow" | "writeIORef" | "modifyIORef" | "readArray" | "getBits8" => 2,
        op if BUILTIN_OPS.contains(&op) => 2,
        "foldl" | "showCon" | "writeArray" | "setBits8" => 3,
        "on" => 4,
        _ => return text::arity(raw),
    })
}

fn find_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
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

fn nothing() -> FrontendExpr {
    make_con(TAG_NOTHING, "Nothing", vec![])
}
