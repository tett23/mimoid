//! Haskell type inference over the CST: Hindley-Milner with type classes, run before lowering
//! (ADR 0049, ADR 0221).
//!
//! The pass checks one module against the interfaces of the modules it imports and
//! records, for the lowering, how every name is resolved and which dictionaries its
//! class predicates need.

mod constraints;
mod exports;
pub(crate) mod families;
pub(crate) mod fundeps;
pub(crate) mod kinds;
pub(crate) mod roles;
pub(crate) mod specialize;

use self::families::{EQUAL, FamilyInfo, Rule, equality, map_equalities, split_equalities};
use crate::definitions::{check_body, check_module, check_pattern_vars, check_scope};
use crate::derive::{
    DERIVED_CONTEXT, STANDALONE, VIA_ANYCLASS, VIA_NEWTYPE, derived_classes, uses_newtype,
};
use crate::extensions::ExtensionSet;
use crate::fixed::FixedInt;
use crate::normalize::INFIX_CON;
use crate::program::{GENERICS, READ_INTERNAL};
use crate::types::*;
use fundeps::Stuck;
use mimoid_lang_common::names::{derived_symbol, symbol_part};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

pub(crate) enum UnboxedKind<'a> {
    Tuple(Vec<&'a CstNode>),
    Sum {
        total: usize,
        index: usize,
        expr: &'a CstNode,
    },
}

pub(crate) fn parse_unboxed_expr(ue: &CstNode) -> Result<UnboxedKind<'_>, String> {
    let mut bars = 0usize;
    let mut index = None;
    let mut exprs = Vec::new();
    for c in &ue.children {
        if c.is_token && c.text.trim() == "|" {
            bars += 1;
        } else if is_pat_item(c) {
            if index.is_none() {
                index = Some(bars);
            }
            exprs.push(c);
        }
    }
    if bars > 0 {
        let expr = exprs
            .into_iter()
            .next()
            .ok_or_else(|| format!("malformed unboxed sum '{}'", text(ue)))?;
        Ok(UnboxedKind::Sum {
            total: bars + 1,
            index: index.unwrap_or(0),
            expr,
        })
    } else {
        Ok(UnboxedKind::Tuple(exprs))
    }
}

/// Whether `n` is an expression, or a view pattern among the parts of a pattern (ADR 0288).
fn is_pat_item(n: &CstNode) -> bool {
    !n.is_token && (n.kind == "ViewPat" || n.kind == "Expr")
}

/// The expressions and the view patterns directly in `n`.
pub(crate) fn pat_items(n: &CstNode) -> Vec<&CstNode> {
    n.children.iter().filter(|c| is_pat_item(c)).collect()
}

/// The function and the pattern of the view pattern `vp`.
pub(crate) fn view_parts(vp: &CstNode) -> Result<(&CstNode, &CstNode), String> {
    match pat_items(vp)[..] {
        [f, pat] => Ok((f, pat)),
        _ => Err("bad view pattern".to_owned()),
    }
}

/// Identifies a CST node across clones: start, end and rule.
pub type Key = (usize, usize, String);

/// The key of the field `f` that the `..` of the record construction `rb` gives.
pub(crate) fn wild_field_key(rb: &CstNode, f: &str) -> Key {
    let (start, end, kind) = key(rb);
    (start, end, format!("{kind}.{f}"))
}

fn implicit_name(n: &CstNode) -> R<String> {
    let id = n.child_rule("VarId").ok_or("bad implicit parameter name")?;
    Ok(format!("?{}", text(id)))
}

pub(crate) fn implicit_binding_symbol(n: &CstNode) -> String {
    format!("_implicit_{}", n.span.start.offset)
}

pub fn key(n: &CstNode) -> Key {
    (n.span.start.offset, n.span.end.offset, n.kind.clone())
}

// ---------------------------------------------------------------------------
// Program-wide declarations
// ---------------------------------------------------------------------------

/// How a value name is implemented.
#[derive(Clone, Debug, PartialEq)]
pub enum ValKind {
    /// A function defined in Haskell source, called by `sym`.
    Fn { sym: String, arity: usize },
    /// A data constructor.
    Ctor,
    /// A method of the class with this qualified name.
    Method { class: String },
    /// A reserved `prim'` builtin of the base library: a signature without a definition,
    /// which the lowering implements with operations of the intermediate representation.
    Prim,
}

#[derive(Clone, Debug)]
pub struct ValInfo {
    pub name: String,
    pub module: String,
    pub scheme: Scheme,
    pub kind: ValKind,
}

/// The builder in the `where` clause of a pattern synonym.
#[derive(Clone, Debug)]
pub enum PatSynBuilder {
    /// One equation with a variable for each argument of the pattern synonym.
    Expr(Vec<String>, CstNode),
    /// Any other equations (`FunBind`), which all take `arity` arguments (ADR 0202).
    Clauses { arity: usize, clauses: Vec<CstNode> },
}

#[derive(Clone, Debug)]
pub struct PatSynInfo {
    pub name: String,
    pub module: String,
    pub params: Vec<String>,
    pub is_record: bool,
    pub match_sym: String,
    pub builder_sym: Option<String>,
    pub pat_rhs: CstNode,
    pub builder: Option<PatSynBuilder>,
    pub bidirectional: bool,
    pub scheme: Scheme,
}

/// A record update through a pattern synonym: the dictionaries of its matcher and its builder.
#[derive(Clone, Debug)]
pub struct SynonymUpdate {
    pub synonym: PatSynInfo,
    pub match_dicts: Vec<Dict>,
    pub build_dicts: Vec<Dict>,
}

#[derive(Clone, Debug)]
pub struct CtorInfo {
    pub name: String,
    pub module: String,
    pub type_name: String,
    /// The type as a function. The type variables that the data type does not have come after
    /// the ones that it has, and a value also holds the dictionaries of the constraints.
    pub scheme: Scheme,
    /// The number of type variables that the data type does not have (ADR 0183).
    pub hidden_vars: u32,
    pub fields: Vec<String>,
    pub strict_fields: Vec<bool>,
    pub is_newtype: bool,
    pub arity: usize,
    /// The declaration is infix, as in `Int :+ Int` (ADR 0223).
    pub is_infix: bool,
    /// All constructors of the type, in declaration order.
    pub siblings: Vec<String>,
}

impl CtorInfo {
    /// Whether a pattern of the constructor brings type variables or dictionaries into scope.
    pub fn is_existential(&self) -> bool {
        self.hidden_vars > 0 || !self.scheme.preds.is_empty()
    }

    /// The number of fields in memory: the dictionaries, then the fields of the source.
    pub fn slots(&self) -> usize {
        self.scheme.preds.len() + self.arity
    }

    /// Whether the type of field `i` has a variable that the data type does not have. Such a
    /// field has no selector function.
    pub fn hides_field(&self, i: usize) -> bool {
        let (args, _) = split_fun(&self.scheme.ty, self.arity);
        let first = self.scheme.ngen - self.hidden_vars;
        args.get(i)
            .is_some_and(|t| (first..self.scheme.ngen).any(|v| has_gen(t, v)))
    }

    /// The number of dictionaries that the value of field `i` takes.
    pub(crate) fn field_dicts(&self, i: usize) -> usize {
        match split_fun(&self.scheme.ty, self.arity).0.get(i) {
            Some(Ty::Forall(q)) => q.preds.len(),
            _ => 0,
        }
    }
}

#[derive(Clone, Debug)]
pub enum TypeEntity {
    /// A data type or newtype: its qualified constructor name and arity.
    Data {
        qual: String,
        arity: usize,
        ctors: Vec<String>,
    },
    Synonym {
        /// The name qualified by the declaring module.
        qual: String,
        params: usize,
        rhs: Ty,
    },
    Class {
        /// The name qualified by the declaring module.
        qual: String,
    },
    /// A type family (ADR 0183).
    Family {
        /// The name qualified by the declaring module.
        qual: String,
        arity: usize,
        /// The qualified name of the class that it is an associated type of.
        class: Option<String>,
    },
}

/// What a module exports.
#[derive(Clone, Debug, Default)]
pub struct ModIface {
    pub name: String,
    pub values: BTreeMap<String, Arc<ValInfo>>,
    pub types: BTreeMap<String, TypeEntity>,
    /// Constructors and fields exported with each type: `T(..)`.
    pub type_subs: BTreeMap<String, Vec<String>>,
    /// The names of `type_subs` that belong to pattern synonyms that the export list puts
    /// with the type: `T(.., P)`.
    pub bundled: BTreeMap<String, Vec<String>>,
    pub ctors: BTreeMap<String, Arc<CtorInfo>>,
    pub pat_syns: BTreeMap<String, PatSynInfo>,
    /// The exports that only the base library sees.
    pub library_only: BTreeSet<String>,
}

impl ModIface {
    /// The interface as a module outside the base library sees it.
    pub(crate) fn hide_library_only(&mut self) {
        for n in std::mem::take(&mut self.library_only) {
            self.values.remove(&n);
            self.types.remove(&n);
            self.type_subs.remove(&n);
            self.ctors.remove(&n);
            for subs in self.type_subs.values_mut() {
                subs.retain(|s| *s != n);
            }
        }
    }
}

/// Declarations shared by all modules of a program.
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub ifaces: BTreeMap<String, ModIface>,
    /// The classes of every module, by qualified name.
    pub classes: BTreeMap<String, ClassInfo>,
    pub instances: Vec<InstInfo>,
    /// The modules that each module imports.
    pub imports: BTreeMap<String, Vec<String>>,
    /// The symbols of the default methods, by qualified class name and method.
    pub default_syms: BTreeMap<(String, String), String>,
    /// The symbols of the methods that instances define, by instance and method.
    pub inst_method_syms: BTreeMap<(usize, String), String>,
    /// The declared fixities of top-level operators and class methods.
    pub fixities: Fixities,
    /// The versions that `SPECIALIZE` makes (ADR 0201).
    pub versions: specialize::Versions,
    /// Every constructor of every module, exported or not, by module and name.
    pub ctors: BTreeMap<(String, String), Arc<CtorInfo>>,
    /// Every pattern synonym of every module, exported or not, by module and name.
    pub pat_syns: BTreeMap<(String, String), PatSynInfo>,
    /// The order in which type arguments decide the variables of a constructor, where it is not
    /// the order of its type, by module and name.
    pub ctor_type_args: BTreeMap<(String, String), Vec<u32>>,
    /// The values without a type signature, which take no type arguments, by module and name.
    pub unsigned: BTreeSet<(String, String)>,
    /// The type families of every module, by qualified name, and their instances.
    pub families: BTreeMap<String, FamilyInfo>,
    pub family_instances: BTreeMap<String, Vec<HaskellFamilyInstance>>,
    /// The roles that annotations give the parameters of types, by qualified name (ADR 0221).
    pub roles: BTreeMap<String, Vec<roles::Role>>,
}

// ---------------------------------------------------------------------------
// Results for the lowering
// ---------------------------------------------------------------------------

/// How an occurrence of a name resolves.
#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    Local,
    /// A top-level value of some module, with its implementation.
    Global(ValKind),
}

#[derive(Clone, Debug)]
pub struct Occ {
    /// The unqualified name.
    pub name: String,
    /// The module that defines the name.
    pub module: String,
    pub resolved: Resolved,
    /// Dictionaries for the predicates of the name's scheme, in scheme order. For a
    /// method, the first is the dictionary of its class.
    pub dicts: Vec<Dict>,
    /// The type of the occurrence.
    pub ty: Ty,
}

/// How a record update builds a constructor again (ADR 0275).
#[derive(Clone, Debug)]
pub struct CtorUpdate {
    pub ctor: Arc<CtorInfo>,
    /// The parameters for the dictionaries in the old value.
    pub old_dicts: Vec<String>,
    /// The dictionaries of the new value.
    pub new_dicts: Vec<Dict>,
}

/// What a numeric literal becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum LitTy {
    Int,
    /// An exact integer (ADR 0175).
    Integer,
    Double,
    Float,
    /// A fixed-width integer type, whose literals wrap at compile time (ADR 0173).
    Fixed(FixedInt),
    /// `Ratio Integer`: a constant numerator and denominator (ADR 0188).
    Rational,
    /// Another type: `fromInteger` / `fromRational` through this `Num` / `Fractional`
    /// dictionary.
    Dict(Dict),
}

#[derive(Clone, Debug, Default)]
pub struct TypeInfo {
    /// Whether `Strict` is on in the module.
    pub is_strict: bool,
    pub occs: HashMap<Key, Occ>,
    /// The use of `main` that starts the program, in the module `Main`.
    pub main: Option<Occ>,
    pub lits: HashMap<Key, LitTy>,
    /// The fixity of each operator between two operands.
    pub fixities: HashMap<Key, Fixity>,
    /// The `Monad` dictionary of each `do` block.
    pub dos: HashMap<Key, Dict>,
    /// The `MonadFail` dictionary of each `p <- e` of a `do` whose pattern can fail (ADR 0201).
    pub do_fails: HashMap<Key, Dict>,
    /// Numeric literal patterns: what the literal becomes and the `Eq` dictionary of the
    /// comparison.
    pub lit_pats: HashMap<Key, (LitTy, Dict)>,
    /// OverloadedStrings literal patterns: `(IsString dict, Eq dict)`.
    pub str_lit_pats: HashMap<Key, (Dict, Dict)>,
    /// The pattern bindings (`FunBind`) of a variable with an unlifted type, which are
    /// matched when they are bound (ADR 0223).
    pub unlifted_binds: HashSet<Key>,
    /// The `Enum` dictionary of each arithmetic sequence (`ListExpr` with `..`).
    pub enums: HashMap<Key, Dict>,
    /// The type of every expression node (`Expr`, `SimpleExpr`, ...) that was inferred.
    pub types: HashMap<Key, Ty>,
    /// Dictionary parameters of top-level bindings, by name.
    pub binding_dicts: BTreeMap<String, Vec<String>>,
    /// The dictionary parameters of local bindings, by their first clause.
    pub local_dicts: HashMap<Key, Vec<String>>,
    /// The parameters for the dictionaries that a constructor pattern takes from the value, by
    /// the node of the constructor.
    pub pattern_dicts: HashMap<Key, Vec<String>>,
    /// Instances declared in this module (indices into `Program::instances`).
    pub module_instances: Vec<usize>,
    /// The instances of `Typeable` that this module makes (ADR 0190).
    pub typeable_instances: Vec<usize>,
    /// The symbols of the top-level functions of this module.
    pub fn_syms: BTreeSet<String>,
    /// Implicit field occurrences generated by `RecordWildCards` (`C {..}`) on a
    /// `RecordBraces` node (ADR 0068).
    pub wild_records: HashMap<Key, Vec<(String, Occ)>>,
    /// Pattern synonyms declared in this module (ADR 0136).
    pub pat_syns: Vec<PatSynInfo>,
    /// The types of the `foreign import`s of this module, and of the bindings of its
    /// `foreign export`s (ADR 0184), by name.
    pub foreign: BTreeMap<String, Ty>,
    /// `\cases` that is a lambda with a parameter `cases`, because `LambdaCase` is off
    /// (ADR 0183).
    pub cases_lambdas: BTreeSet<Key>,
    /// Record updates, by `RecordBraces` node, whose fields belong to a pattern synonym
    /// (ADR 0183).
    pub synonym_updates: HashMap<Key, SynonymUpdate>,
    /// The constructors that each other record update accepts, by `RecordBraces` node (ADR 0275).
    pub record_updates: HashMap<Key, Vec<CtorUpdate>>,
    /// The parameters for the dictionaries of each argument and field value whose quantified
    /// type has constraints (ADR 0183).
    pub quantified_args: HashMap<Key, Vec<String>>,
}

fn dm_sym(module_sym: &str, class: &str, method: &str) -> String {
    crate::lower::clean_hs_sym(&format!("{module_sym}__dm_{}_{method}", base_of(class)))
}

fn inst_method_sym(inst_sym: &str, method: &str) -> String {
    crate::lower::clean_hs_sym(&format!("{inst_sym}__{method}"))
}

/// The dictionary constructor of a class. Like the constructors of data types, it keeps the
/// qualified name as it is, so that two classes never share one.
pub fn dict_ctor_name(class: &str) -> String {
    format!("_Dict_{class}")
}

impl Program {
    /// Whether instance `i` takes method `m` from the default of its class, and `m` is one
    /// value for the whole instance: neither has a context and the default has no arguments.
    /// The instance has a function of its own for it, which is evaluated once (ADR 0220).
    pub(crate) fn shares_default(&self, i: usize, m: &str) -> bool {
        let inst = &self.instances[i];
        let class = &self.classes[&inst.class];
        inst.context.is_empty()
            && inst.via.is_none()
            && !inst.methods.iter().any(|(n, ..)| n == m)
            && class.default_of(m).is_some_and(|d| d.arity == 0)
            && class
                .methods
                .iter()
                .any(|(n, s)| n == m && s.preds.is_empty() && !crate::lower::is_unlifted_ty(&s.ty))
    }
}

/// Something of a class or an instance that has a symbol.
enum ClassItem {
    /// The default of a method, by qualified class name.
    Default(String, String),
    Instance(usize),
    InstanceMethod(usize, String),
}

impl ClassItem {
    fn symbol(&self, prog: &Program) -> String {
        match self {
            ClassItem::Default(class, m) => dm_sym(&prog.classes[class].module_sym, class, m),
            ClassItem::Instance(i) => prog.instances[*i].sym.clone(),
            ClassItem::InstanceMethod(i, m) => inst_method_sym(&prog.instances[*i].sym, m),
        }
    }

    fn set_symbol(self, prog: &mut Program, sym: String) {
        match self {
            ClassItem::Default(class, m) => {
                prog.default_syms.insert((class, m), sym);
            }
            ClassItem::Instance(i) => prog.instances[i].sym = sym,
            ClassItem::InstanceMethod(i, m) => {
                prog.inst_method_syms.insert((i, m), sym);
            }
        }
    }
}

/// The classes and instances of a module that have symbols, in declaration order.
fn class_items(prog: &Program, module: &str, root: &CstNode, info: &TypeInfo) -> Vec<ClassItem> {
    let mut instances = info.module_instances.iter().copied();
    let mut out = Vec::new();
    for td in top_decls(root) {
        if let Some(cd) = td.child_rule("ClassDecl") {
            let name = cd
                .child_rule("ClassBody")
                .and_then(|b| b.child_rule("ConId"));
            let class = format!("{module}.{}", name.map(text).unwrap_or_default());
            if let Some(ci) = prog.classes.get(&class) {
                let defaults = ci.defaults.iter();
                out.extend(defaults.map(|d| ClassItem::Default(class.clone(), d.method.clone())));
            }
        } else if td.child_rule("InstanceDecl").is_some()
            && let Some(i) = instances.next()
        {
            out.push(ClassItem::Instance(i));
            let methods = prog.instances[i].methods.iter();
            out.extend(methods.map(|(m, ..)| ClassItem::InstanceMethod(i, m.clone())));
            let defaults = prog.classes[&prog.instances[i].class].defaults.iter();
            let shared = defaults.filter(|d| prog.shares_default(i, &d.method));
            out.extend(shared.map(|d| ClassItem::InstanceMethod(i, d.method.clone())));
        }
    }
    out.extend(
        info.typeable_instances
            .iter()
            .map(|i| ClassItem::Instance(*i)),
    );
    out
}

/// Gives every instance, instance method and default method its own symbol (ADR 0180).
/// Replacing the characters that a symbol cannot have can make two of them equal: the later
/// one, in the order of `mods` and then of the declarations, gets a number.
pub(crate) fn assign_class_symbols(prog: &mut Program, mods: &[(&str, &CstNode, &TypeInfo)]) {
    let mut used: BTreeSet<String> = mods
        .iter()
        .flat_map(|(.., info)| info.fn_syms.iter().cloned())
        .collect();
    // Every symbol that needs no number is taken before the first number is chosen. The
    // methods of an instance wait with it, because their symbols start with its symbol.
    let mut waiting = Vec::new();
    let mut waiting_instances = BTreeSet::new();
    for (module, root, info) in mods {
        for item in class_items(prog, module, root, info) {
            let sym = item.symbol(prog);
            let waits =
                matches!(&item, ClassItem::InstanceMethod(i, _) if waiting_instances.contains(i));
            if !waits && used.insert(sym.clone()) {
                item.set_symbol(prog, sym);
                continue;
            }
            if let ClassItem::Instance(i) = &item {
                waiting_instances.insert(*i);
            }
            waiting.push(item);
        }
    }
    for item in waiting {
        let stem = item.symbol(prog);
        let sym = std::iter::once(stem.clone())
            .chain((2..).map(|n| format!("{stem}_{n}")))
            .find(|s| !used.contains(s))
            .expect("the numbers do not end");
        used.insert(sym.clone());
        item.set_symbol(prog, sym);
    }
}

fn class_list(classes: &[String]) -> String {
    let names: Vec<&str> = classes.iter().map(|c| class_display(c)).collect();
    names.join(", ")
}

// ---------------------------------------------------------------------------
// Module scope
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct Scope {
    /// Unqualified and qualified (`Q.x`) value names in scope.
    values: BTreeMap<String, Vec<Arc<ValInfo>>>,
    types: BTreeMap<String, Vec<TypeEntity>>,
    ctors: BTreeMap<String, Vec<Arc<CtorInfo>>>,
    pat_syns: BTreeMap<String, Vec<PatSynInfo>>,
}

fn same_val(a: &ValInfo, b: &ValInfo) -> bool {
    a.name == b.name && a.module == b.module
}

impl Scope {
    fn add_value(&mut self, name: String, v: Arc<ValInfo>) {
        let e = self.values.entry(name).or_default();
        if !e.iter().any(|x| same_val(x, &v)) {
            e.push(v);
        }
    }
    fn add_type(&mut self, name: String, t: TypeEntity) {
        let e = self.types.entry(name).or_default();
        let id = type_entity_id(&t);
        if !e.iter().any(|x| type_entity_id(x) == id) {
            e.push(t);
        }
    }
    fn add_ctor(&mut self, name: String, c: Arc<CtorInfo>) {
        let e = self.ctors.entry(name).or_default();
        if !e.iter().any(|x| x.name == c.name && x.module == c.module) {
            e.push(c);
        }
    }
    fn add_pat_syn(&mut self, name: String, p: PatSynInfo) {
        let e = self.pat_syns.entry(name).or_default();
        if let Some(existing) = e
            .iter_mut()
            .find(|x| x.name == p.name && x.module == p.module)
        {
            *existing = p;
        } else {
            e.push(p);
        }
    }
}

fn is_class(t: &TypeEntity) -> bool {
    matches!(t, TypeEntity::Class { .. })
}

fn type_entity_id(t: &TypeEntity) -> String {
    match t {
        TypeEntity::Data { qual, .. } => qual.clone(),
        TypeEntity::Synonym { qual, .. } => format!("syn {qual}"),
        TypeEntity::Class { qual } => format!("class {qual}"),
        TypeEntity::Family { qual, .. } => qual.clone(),
    }
}

// ---------------------------------------------------------------------------
// CST helpers
// ---------------------------------------------------------------------------

pub(crate) fn text(n: &CstNode) -> String {
    n.collect_text().trim().to_owned()
}

fn strip_parens(t: &str) -> String {
    let t = t.trim();
    t.strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .map_or(t, str::trim)
        .to_owned()
}

pub(crate) fn name_of(qn: &CstNode) -> String {
    strip_parens(&text(qn))
}

pub(crate) fn is_conname(raw: &str) -> bool {
    let b = base_of(raw);
    b.starts_with(|c: char| c.is_ascii_uppercase()) || b.starts_with(':')
}

/// An import list: whether it hides, and its items.
type ImportSpec = (bool, Vec<ImportItemSpec>);

enum ImportItemSpec {
    Entity {
        name: String,
        /// `type T`
        is_type: bool,
        subs: ImportSubs,
    },
    /// `pattern P`
    Pattern(String),
}

/// The part in parentheses of an item of an import list.
#[derive(Clone)]
enum ImportSubs {
    /// `T`
    Absent,
    /// `T(..)`
    All,
    /// `T()` and `T(A, b)`
    Listed(Vec<String>),
}

fn rules(n: &CstNode) -> impl Iterator<Item = &CstNode> {
    n.children.iter().filter(|c| !c.is_token)
}

/// The operator of an `InfixOp` node or a `$` token, backticks removed.
pub(crate) fn op_text(n: &CstNode) -> String {
    let t = text(n);
    t.strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .map_or(t.clone(), |s| s.trim().to_owned())
}

/// The operators of an `OpExpr`, with their nodes.
pub(crate) fn op_nodes(oe: &CstNode) -> Vec<&CstNode> {
    oe.children
        .iter()
        .filter(|c| (c.is_token && c.text.trim() == "$") || (!c.is_token && c.kind == "InfixOp"))
        .collect()
}

/// Whether a `-` precedes the term `nt`.
pub(crate) fn is_negated(nt: &CstNode) -> bool {
    nt.children
        .iter()
        .any(|c| c.is_token && c.text.trim() == "-")
}

/// The operators of `oe`, with the fixities that `fixity` finds.
pub(crate) fn op_fixities_of(
    ops: &[&CstNode],
    mut fixity: impl FnMut(&CstNode) -> R<Fixity>,
) -> R<Vec<OpFixity>> {
    ops.iter()
        .map(|op| {
            let (prec, assoc) = fixity(op)?;
            let name = op_text(op);
            Ok(OpFixity { name, prec, assoc })
        })
        .collect()
}

/// A top-level or local binding head: the name and the number of argument patterns, or
/// `None` for a pattern binding.
pub fn funbind_head(fb: &CstNode) -> Option<(String, usize)> {
    let lhs = fb.child_rule("FunBindAt")?.child_rule("LhsExpr")?;
    let aes = lhs.child_rules("AppExpr");
    let ops = lhs.child_rules("InfixOp");
    if !ops.is_empty() && aes.len() >= 2 {
        let op = op_text(ops[0]);
        if is_conname(&op) {
            return None;
        }
        return Some((op, 2));
    }
    let ae = aes.first()?;
    let ses = ae.child_rules("SimpleExpr");
    let first = ses.first()?;
    let qn = first.child_rule("QName");
    match qn {
        Some(q) if first.child_rule("RecordBraces").is_none() => {
            let n = name_of(q);
            if is_conname(&n) {
                None
            } else {
                Some((n, ses.len() - 1))
            }
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Inference state
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Ev {
    /// The instance, applied to the evidence of its context.
    Inst(usize, Vec<usize>),
    Dict(Dict),
    /// The evidence of the same constraint in the same scope.
    Same(usize),
}

/// A constraint that had or has to be solved, by its number.
#[derive(Clone, Debug)]
struct Evidence {
    pred: Pred,
    /// The constraint whose instance has this one in its context.
    parent: Option<usize>,
    ev: Option<Ev>,
}

/// A constraint to solve, for `Infer::evidence[id]`.
#[derive(Clone, Copy, Debug)]
struct Wanted {
    id: usize,
    level: u32,
    /// What may be assumed where the constraint was born: an index in `Infer::given_scopes`.
    scope: usize,
    /// The constraint of the source that led to this one, and the instances between them.
    root: usize,
    depth: usize,
    /// Where the source gives rise to `root`.
    place: Place,
}

/// A line and a column of the source.
pub(crate) type Place = (usize, usize);

pub(crate) fn place(n: &CstNode) -> Place {
    (n.span.start.line, n.span.start.column)
}

pub(crate) fn at_place((line, column): Place, e: &str) -> String {
    format!("{line}:{column}: {e}")
}

#[derive(Clone, Debug)]
struct Given {
    pred: Pred,
    dict: Dict,
    /// The dictionary comes from the constraint of the instance whose method is checked. Its
    /// superclasses are used only if no instance is chosen, because the instances give the same
    /// dictionaries from the context.
    last: bool,
}

/// The constraints that a signature or an instance lets its body assume, with their
/// superclasses, and the scope around it (ADR 0221).
#[derive(Clone, Debug, Default)]
struct GivenScope {
    parent: Option<usize>,
    givens: Vec<Given>,
    /// The equalities that may be assumed.
    rules: Vec<Rule>,
    /// The highest level of the variables that may not be decided here, because `rules` are
    /// about types from outside.
    closed: Option<u32>,
}

#[derive(Clone, Debug)]
struct LocalVar {
    scheme: Scheme,
    /// Whether it takes type arguments: it has a type signature.
    signed: bool,
    /// The index in `Infer::local_groups` of the group whose dictionary parameters it takes.
    group: Option<usize>,
    /// Whether the binding takes no undecided types from outside: only then `MonoLocalBinds`
    /// lets the bindings that use it be generalized (ADR 0221).
    closed: bool,
}

/// The type of a type argument, or nothing for `@_`.
type TypeArg = Option<Ty>;

/// A group of local bindings that take dictionaries, without signatures (ADR 0221).
#[derive(Clone, Debug)]
struct LocalGroup {
    /// The group whose bindings contain this one.
    parent: Option<usize>,
    scope: usize,
    /// The generalized type variables.
    quant: Vec<u32>,
    /// The constraints on them, and the names of the parameters for their dictionaries.
    params: Vec<(Pred, String)>,
    members: Vec<Key>,
    /// Whether it has a binding `!p = e`. GHC evaluates that one only at its uses if it takes
    /// dictionaries, so it keeps them.
    strict: bool,
    /// The types in place of `quant` and the constraints of each use.
    uses: Vec<(Vec<Ty>, Vec<usize>)>,
}

type FieldOccRaw = (String, String, String, Resolved, Vec<usize>, Ty);

/// A constructor, the parameters for its old dictionaries, and the evidence of the new ones.
type CtorUpdateRaw = (Arc<CtorInfo>, Vec<String>, Vec<usize>);

pub struct Infer<'p> {
    prog: &'p Program,
    module: String,
    /// Whether the module belongs to the base library.
    is_lib: bool,
    module_sym: String,
    scope: Scope,
    own_top: BTreeMap<String, Arc<ValInfo>>,
    subst: Vec<Option<Ty>>,
    levels: Vec<u32>,
    rigid: Vec<bool>,
    /// The variables that cannot be quantified types: those of the uses of a scheme.
    instantiated: Vec<bool>,
    /// Whether a type so far contains a quantified type. Most modules have none.
    uses_forall: bool,
    /// The type that the expression to infer next should have, if it has quantified types.
    hint: Option<Ty>,
    /// See [`TypeInfo::quantified_args`].
    quantified_args: HashMap<Key, Vec<String>>,
    level: u32,
    wanted: Vec<Wanted>,
    evidence: Vec<Evidence>,
    /// The scopes of assumptions. The first one is the top level, which has none.
    given_scopes: Vec<GivenScope>,
    /// Whether a scope has a `closed` level, and a rule for a variable.
    has_closed_scopes: bool,
    has_assumed_vars: bool,
    families: BTreeMap<String, FamilyInfo>,
    own_family_instances: Vec<HaskellFamilyInstance>,
    /// The names of the constructors that the module declares.
    own_ctors: BTreeSet<String>,
    /// How many type families are being reduced inside each other.
    reductions: std::cell::Cell<u32>,
    /// Whether some class has an equality.
    has_class_equalities: bool,
    /// The constraints whose superclasses gave their equalities to the solver.
    expanded: BTreeSet<usize>,
    /// The equalities that `unify` could not decide.
    stuck: Vec<(Ty, Ty)>,
    /// The place of the expression that is being inferred.
    here: Place,
    given_scope: usize,
    /// The solved constraints without undecided type variables, by scope.
    solved: BTreeMap<(usize, Pred), usize>,
    /// How many constraints each constraint of the source led to.
    led_to: BTreeMap<usize, usize>,
    /// The constraints of the source that cannot be solved, with the errors. The first one in
    /// the source is reported at the end of the top-level group.
    failed: BTreeMap<usize, (Place, String)>,
    /// The instances of each class, in the order of declaration.
    class_instances: BTreeMap<String, Vec<usize>>,
    locals: Vec<BTreeMap<String, LocalVar>>,
    /// The number of each binding in scope, one map for each local scope.
    local_numbers: Vec<BTreeMap<String, u32>>,
    next_local_number: u32,
    /// The number of the scopes in `locals` that are outside of the innermost `static`.
    static_scope: usize,
    /// The variables bound so far, from left to right, by the patterns that are being matched
    /// together. A view pattern uses them (ADR 0136). `None` outside such patterns.
    pat_left: Option<Vec<(String, Ty)>>,
    /// Whether the pattern that is being matched is the left side of a pattern binding, whose
    /// view patterns do not see the bindings of the innermost group (ADR 0288).
    is_binding_pattern: bool,
    /// The functions and variables of the top level, and whether they are out of scope.
    top_bindings: BTreeSet<String>,
    hides_top_bindings: bool,
    /// The declared fixities of local bindings.
    local_fixities: Fixities,
    op_fixities: HashMap<Key, Fixity>,
    scoped_tvars: BTreeMap<String, Ty>,
    /// Whether the annotations of the patterns bring new type variables into scope.
    binds_types: bool,
    /// The type arguments that the next name takes, and `None` for `@_`.
    type_args: Vec<TypeArg>,
    own_ctor_type_args: BTreeMap<(String, String), Vec<u32>>,
    own_unsigned: BTreeSet<(String, String)>,
    /// The node of the use of `main` that starts the program.
    main: Option<Key>,
    occ_raw: Vec<(Key, String, String, Resolved, Vec<usize>, Ty)>,
    wild_records_raw: Vec<(Key, Vec<FieldOccRaw>)>,
    lit_raw: Vec<(Key, usize, bool)>,
    litpat_raw: Vec<(Key, usize, usize)>,
    strlitpat_raw: Vec<(Key, usize, usize)>,
    /// The types of the lazy patterns and of their variables.
    lazy_raw: Vec<Ty>,
    /// The types of the variables of each pattern binding.
    pat_bind_raw: Vec<(Key, Vec<Ty>)>,
    enum_raw: Vec<(Key, usize)>,
    cases_lambdas: BTreeSet<Key>,
    synonym_updates_raw: Vec<(Key, PatSynInfo, Vec<usize>, Vec<usize>)>,
    record_updates_raw: Vec<(Key, Vec<CtorUpdateRaw>)>,
    do_raw: Vec<(Key, usize)>,
    do_fail_raw: Vec<(Key, usize)>,
    types_raw: Vec<(Key, Ty)>,
    binding_dicts: BTreeMap<String, Vec<String>>,
    /// The dictionary parameters of local bindings, by their first clause.
    local_dicts: HashMap<Key, Vec<String>>,
    pattern_dicts: HashMap<Key, Vec<String>>,
    /// The assumptions of the patterns whose variables are not in scope yet.
    pattern_givens: Vec<Given>,
    /// The number of patterns of existential constructors so far.
    opened_patterns: usize,
    /// How many patterns that can fail to match have been read (ADR 0201).
    failable_patterns: usize,
    local_groups: Vec<LocalGroup>,
    /// The groups around the binding that is inferred, by the types that they generalize.
    enclosing_group: Option<usize>,
    /// The evidence in place of the dictionary parameters of the groups with one use.
    fixed_params: BTreeMap<String, usize>,
    /// The constraints of uses that do not pass a dictionary.
    unpassed: BTreeSet<usize>,
    /// The types of the `default` declaration.
    defaults: Vec<Ty>,
    /// The uses of variables so far: the index in `locals` of the scope that binds the
    /// variable, and its name. A top-level variable of the module has no scope.
    var_uses: Vec<(Option<usize>, String)>,
    fresh_dict: usize,
    extensions: ExtensionSet,
    /// Instances added by this module: (index in the extended list, info).
    new_instances: Vec<InstInfo>,
    new_versions: specialize::Versions,
    /// Where the source has each of `new_instances`.
    instance_places: Vec<Place>,
    new_classes: BTreeMap<String, ClassInfo>,
    /// The classes that have a functional dependency or a superclass that leads to one.
    dependent_classes: BTreeSet<String>,
    /// The modules that this module imports.
    imports: Vec<String>,
    /// The types of constructors whose variables are checked after the classes are declared.
    unchecked_ctors: Vec<(Place, String, Scheme)>,
    /// The number of parameters of the classes of this module, also of those not yet in
    /// `new_classes`: a signature may use a class that is declared below.
    own_class_params: BTreeMap<String, usize>,
    /// See [`Program::roles`].
    own_roles: BTreeMap<String, Vec<roles::Role>>,
    imported_quals: BTreeSet<String>,
    pat_syn_decls: Vec<PatSynDecl>,
    own_pat_syns: Vec<PatSynInfo>,
    /// See [`TypeInfo::foreign`].
    foreign_types: BTreeMap<String, Ty>,
    /// Per type, the names and modules of what an import's export list put with it.
    bundled: BTreeMap<String, BTreeSet<(String, String)>>,
    /// Whether the bodies with known types are left for later. See [`ModuleEnv`].
    defers: bool,
    /// See [`ModuleEnv`].
    pending: BTreeMap<String, Vec<(String, Ty)>>,
}

#[derive(Clone)]
struct PatSynDecl {
    name: String,
    has_sig: bool,
    params: Vec<String>,
    is_record: bool,
    match_sym: String,
    builder_sym: Option<String>,
    pat_rhs: CstNode,
    builder: Option<PatSynBuilder>,
    bidirectional: bool,
    scheme: Scheme,
}

pub(crate) type R<T> = Result<T, String>;

impl<'p> Infer<'p> {
    fn fresh(&mut self) -> Ty {
        let v = self.subst.len() as u32;
        self.subst.push(None);
        self.levels.push(self.level);
        self.rigid.push(false);
        self.instantiated.push(false);
        Ty::Var(v)
    }

    /// The type of a type variable of a scheme at a use. It cannot be a quantified type.
    fn fresh_instance(&mut self) -> Ty {
        let t = self.fresh();
        if let Ty::Var(v) = t {
            self.instantiated[v as usize] = true;
        }
        t
    }

    /// Whether `t` contains a quantified type.
    fn has_forall(&self, t: &Ty) -> bool {
        fn go(s: &Infer<'_>, t: &Ty) -> bool {
            match t {
                Ty::Var(v) => s.subst[*v as usize].as_ref().is_some_and(|t| go(s, t)),
                Ty::App(a, b) => go(s, a) || go(s, b),
                Ty::Forall(_) => true,
                _ => false,
            }
        }
        self.uses_forall && go(self, t)
    }

    fn fresh_at(&mut self, level: u32) -> Ty {
        let t = self.fresh_instance();
        if let Ty::Var(v) = t {
            self.levels[v as usize] = level;
        }
        t
    }

    fn fresh_rigid(&mut self) -> Ty {
        let t = self.fresh();
        if let Ty::Var(v) = t {
            self.rigid[v as usize] = true;
        }
        t
    }

    fn prune(&self, t: &Ty) -> Ty {
        match t {
            Ty::Var(v) => match &self.subst[*v as usize] {
                Some(t2) => self.prune(t2),
                None if self.has_assumed_vars => match self.assumed_var(*v) {
                    Some(t2) => self.prune(&t2),
                    None => t.clone(),
                },
                None => t.clone(),
            },
            Ty::App(..) | Ty::Con(_) if !self.families.is_empty() => {
                self.reduce(t).unwrap_or_else(|| t.clone())
            }
            _ => t.clone(),
        }
    }

    fn zonk(&self, t: &Ty) -> Ty {
        match t {
            Ty::Var(v) => match &self.subst[*v as usize] {
                Some(t) => self.zonk(t),
                None if self.has_assumed_vars => match self.assumed_var(*v) {
                    Some(t) => self.zonk(&t),
                    None => t.clone(),
                },
                None => t.clone(),
            },
            Ty::App(..) | Ty::Con(_)
                if self.family_app(t).is_some()
                    && let Some(t) = self.reduce(t) =>
            {
                self.zonk(&t)
            }
            Ty::App(a, b) => tapp(self.zonk(a), self.zonk(b)),
            Ty::Forall(q) => q.map(&|t| self.zonk(t)),
            t => t.clone(),
        }
    }

    fn zonk_scheme(&self, s: &Scheme) -> Scheme {
        Scheme {
            ngen: s.ngen,
            preds: s.preds.iter().map(|p| self.zonk_pred(p)).collect(),
            equalities: map_equalities(&s.equalities, |t| self.zonk(t)),
            ty: self.zonk(&s.ty),
        }
    }

    /// Replaces the solved variables of a scheme, and quantifies over the others.
    fn close_scheme(&self, s: &Scheme) -> Scheme {
        let z = self.zonk_scheme(s);
        let mut open = Vec::new();
        z.ty.vars(&mut open);
        let gen_at = |t: &Ty| gen_over(t, z.ngen, &open);
        Scheme {
            ngen: z.ngen + open.len() as u32,
            preds: z.preds.iter().map(|p| p.map(gen_at)).collect(),
            equalities: z
                .equalities
                .iter()
                .map(|(a, b)| (gen_at(a), gen_at(b)))
                .collect(),
            ty: gen_at(&z.ty),
        }
    }

    fn show(&self, t: &Ty) -> String {
        display_ty(&self.zonk(t))
    }

    /// Makes `t` a type that `v` can stand for: it has no variable of an inner level. The error
    /// is empty if `t` contains `v`.
    fn occurs_adjust(&mut self, v: u32, t: &Ty) -> R<()> {
        match self.prune(t) {
            Ty::Var(w) => {
                if w == v {
                    return Err(String::new());
                }
                let lv = self.levels[v as usize];
                if self.levels[w as usize] > lv && self.rigid[w as usize] {
                    return Err(format!(
                        "type mismatch: the type variable '{}' would escape its scope",
                        self.show(&Ty::Var(w))
                    ));
                }
                if self.levels[w as usize] > lv {
                    self.levels[w as usize] = lv;
                }
                self.instantiated[w as usize] |= self.instantiated[v as usize];
                Ok(())
            }
            Ty::App(a, b) => {
                self.occurs_adjust(v, &a)?;
                self.occurs_adjust(v, &b)
            }
            Ty::Forall(q) => {
                if self.instantiated[v as usize] {
                    return Err(format!(
                        "type mismatch: a type variable cannot stand for the quantified type '{}' (ImpredicativeTypes)",
                        self.show(t)
                    ));
                }
                q.types().try_for_each(|t| self.occurs_adjust(v, t))
            }
            _ => Ok(()),
        }
    }

    /// Makes `a` and `b` equal. An equality of type families that nothing decides yet becomes a
    /// constraint.
    fn unify(&mut self, a: &Ty, b: &Ty) -> R<()> {
        let r = self.unify_types(a, b);
        if !self.stuck.is_empty() {
            self.defer_stuck();
        }
        if r.is_err() {
            self.check_reductions()?;
        }
        r
    }

    fn unify_types(&mut self, a: &Ty, b: &Ty) -> R<()> {
        let a = self.prune(a);
        let b = self.prune(b);
        match (&a, &b) {
            (Ty::Var(x), Ty::Var(y)) if x == y => Ok(()),
            (Ty::Con(x), _) if x == "GHC.Exts.Any" => Ok(()),
            (_, Ty::Con(y)) if y == "GHC.Exts.Any" => Ok(()),
            (Ty::Var(x), _) if !self.rigid[*x as usize] && self.is_touchable(*x) => {
                self.bind(*x, &b)
            }
            (_, Ty::Var(y)) if !self.rigid[*y as usize] && self.is_touchable(*y) => {
                self.bind(*y, &a)
            }
            (Ty::Var(x), _) | (_, Ty::Var(x)) if !self.rigid[*x as usize] => {
                self.stuck.push((self.zonk(&a), self.zonk(&b)));
                Ok(())
            }
            _ if self.family_app(&a).is_some() || self.family_app(&b).is_some() => {
                self.unify_family(&a, &b)
            }
            (Ty::Con(x), Ty::Con(y)) if x == y => Ok(()),
            (Ty::App(f1, a1), Ty::App(f2, a2)) => {
                self.unify_types(f1, f2)?;
                self.unify_types(a1, a2)
            }
            (Ty::Forall(p), Ty::Forall(q))
                if p.nvars == q.nvars
                    && p.preds
                        .iter()
                        .map(|p| &p.class)
                        .eq(q.preds.iter().map(|p| &p.class)) =>
            {
                self.level += 1;
                let vars: Vec<Ty> = (0..p.nvars).map(|_| self.fresh_rigid()).collect();
                let ((pt, ps), (qt, qs)) = (p.at(&vars), q.at(&vars));
                let args = |ps: Vec<Pred>| ps.into_iter().flat_map(|p| p.args);
                let r = std::iter::once(pt)
                    .chain(args(ps))
                    .zip(std::iter::once(qt).chain(args(qs)))
                    .try_for_each(|(a, b)| self.unify_types(&a, &b));
                self.level -= 1;
                r
            }
            _ => Err(format!(
                "type mismatch: expected '{}', found '{}'",
                self.show(&a),
                self.show(&b)
            )),
        }
    }

    fn bind(&mut self, v: u32, t: &Ty) -> R<()> {
        let adjusted = self.occurs_adjust(v, t);
        if matches!(&adjusted, Err(e) if e.is_empty()) && !self.occurs_outside_families(v, t) {
            self.stuck.push((Ty::Var(v), self.zonk(t)));
            return Ok(());
        }
        adjusted.map_err(|e| {
            if e.is_empty() {
                format!(
                    "infinite type: t{v} occurs in '{}' (type mismatch)",
                    self.show(t)
                )
            } else {
                e
            }
        })?;
        self.subst[v as usize] = Some(t.clone());
        Ok(())
    }

    fn unify_at(&mut self, a: &Ty, b: &Ty, what: &str) -> R<()> {
        self.unify(a, b).map_err(|e| format!("{e} in {what}"))
    }

    fn instantiate(&mut self, s: &Scheme) -> (Ty, Vec<Pred>) {
        self.instantiate_in(s, None)
    }

    /// `instantiate`, where the type arguments decide the variables in the order `order`.
    fn instantiate_in(&mut self, s: &Scheme, order: Option<&[u32]>) -> (Ty, Vec<Pred>) {
        self.uses_forall |= s.ty.has_forall();
        let vars = self.instance_vars(s.ngen, order);
        self.require_equalities(&s.equalities, &vars);
        Self::instantiate_at(s, &vars)
    }

    /// Types for the `n` variables of a type: those of `type_args`, in the order `order`, and new
    /// ones for the others.
    fn instance_vars(&mut self, n: u32, order: Option<&[u32]>) -> Vec<Ty> {
        let mut vars: Vec<Ty> = (0..n).map(|_| self.fresh_instance()).collect();
        let taken = self.type_args.len().min(vars.len());
        for (i, t) in self.type_args.drain(..taken).enumerate() {
            let at = order.map_or(i, |o| o[i] as usize);
            if let Some(t) = t {
                vars[at] = t;
            }
        }
        vars
    }

    fn instantiate_at(s: &Scheme, vars: &[Ty]) -> (Ty, Vec<Pred>) {
        let sub = |i: u32| vars[i as usize].clone();
        let ty = s.ty.map_gen(&sub);
        let preds = s.preds.iter().map(|p| p.map(|t| t.map_gen(&sub))).collect();
        (ty, preds)
    }

    fn use_global(&mut self, v: &ValInfo) {
        if v.module == self.module {
            self.var_uses.push((None, v.name.clone()));
        }
    }

    /// The type of a use of the local variable, and the constraints whose dictionaries it takes.
    fn use_local(&mut self, node: &CstNode, name: &str, lv: &LocalVar) -> (Ty, Vec<usize>) {
        let scope = self.locals.iter().rposition(|sc| sc.contains_key(name));
        self.var_uses.push((scope, name.to_owned()));
        let vars = self.instance_vars(lv.scheme.ngen, None);
        self.require_equalities(&lv.scheme.equalities, &vars);
        let (t, preds) = Self::instantiate_at(&lv.scheme, &vars);
        let ids: Vec<usize> = preds.into_iter().map(|p| self.want(node, p)).collect();
        if let Some(g) = lv.group {
            self.local_groups[g].uses.push((vars, ids.clone()));
        }
        // A variable of a pattern can have a quantified type (ADR 0183).
        if let Ty::Forall(q) = self.prune(&t) {
            let vars = self.instance_vars(q.nvars, None);
            let (t, preds) = q.at(&vars);
            let ids = preds.into_iter().map(|p| self.want(node, p)).collect();
            return (t, ids);
        }
        (t, ids)
    }

    /// Instantiates `s` for a use at `node`, with the constraints of the use.
    fn use_scheme(&mut self, node: &CstNode, s: &Scheme) -> (Ty, Vec<usize>) {
        let (t, preds) = self.instantiate(s);
        let ids = preds.into_iter().map(|p| self.want(node, p)).collect();
        (t, ids)
    }

    /// A constraint that `node` gives rise to.
    fn want(&mut self, node: &CstNode, pred: Pred) -> usize {
        self.want_at(place(node), pred)
    }

    fn new_evidence(&mut self, pred: Pred, parent: Option<usize>) -> usize {
        self.evidence.push(Evidence {
            pred,
            parent,
            ev: None,
        });
        self.evidence.len() - 1
    }

    /// Runs `f` where `givens` may be assumed, too.
    fn with_givens<T>(&mut self, givens: &[Given], f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.with_assumptions(givens, &[], f)
    }

    /// `with_givens`, where `equalities` may be assumed, too. The types that the scope brings
    /// have the current level.
    fn with_assumptions<T>(
        &mut self,
        givens: &[Given],
        equalities: &[(Ty, Ty)],
        f: impl FnOnce(&mut Self) -> R<T>,
    ) -> R<T> {
        if givens.is_empty() && equalities.is_empty() {
            return f(self);
        }
        let outer = self.given_scope;
        self.given_scopes.push(GivenScope {
            parent: Some(outer),
            givens: givens
                .iter()
                .rev()
                .flat_map(|g| self.given_closure(g))
                .collect(),
            ..GivenScope::default()
        });
        self.given_scope = self.given_scopes.len() - 1;
        let of_classes = self.given_equalities(&self.given_scopes[self.given_scope].givens);
        let level = self.level.saturating_sub(1);
        let r = equalities
            .iter()
            .chain(&of_classes)
            .try_for_each(|(a, b)| self.assume_equal(a, b, level))
            .and_then(|()| f(self));
        self.given_scope = outer;
        r
    }

    fn lookup_local(&self, name: &str) -> Option<&LocalVar> {
        self.locals.iter().rev().find_map(|m| m.get(name))
    }

    /// The body of `static` must not use a variable `name` from outside of it (ADR 0183).
    fn check_static(&self, name: &str) -> R<()> {
        let outside = &self.locals[..self.static_scope];
        let inside = &self.locals[self.static_scope..];
        if outside.iter().any(|m| m.contains_key(name))
            && !inside.iter().any(|m| m.contains_key(name))
        {
            return Err(format!(
                "'{name}' is used in a static form but it is not a top-level name"
            ));
        }
        Ok(())
    }

    fn lookup_value(&self, raw: &str) -> R<Arc<ValInfo>> {
        if split_qual(raw).is_none()
            && let Some(v) = self.own_value(raw)
        {
            return Ok(v.clone());
        }
        match self.values_named(raw).as_slice() {
            [v] => Ok((*v).clone()),
            [] => Err(format!("unknown function '{raw}'")),
            vs => Err(format!(
                "ambiguous name '{raw}': defined in {}",
                vs.iter()
                    .map(|v| v.module.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    /// The value `name` of this module, if it is in scope.
    fn own_value(&self, name: &str) -> Option<&Arc<ValInfo>> {
        let hidden = self.hides_top_bindings && self.top_bindings.contains(name);
        self.own_top.get(name).filter(|_| !hidden)
    }

    fn lookup_ctor(&self, raw: &str) -> R<Arc<CtorInfo>> {
        let qualified = split_qual(raw).is_some();
        let pat_syns = self.scope.pat_syns.get(raw).map_or(0, Vec::len);
        match self.scope.ctors.get(raw).map(Vec::as_slice) {
            Some([_]) if qualified && pat_syns > 0 => Err(format!("ambiguous constructor '{raw}'")),
            Some([c]) => Ok(c.clone()),
            Some([]) | None if qualified && pat_syns > 1 => {
                Err(format!("ambiguous constructor '{raw}'"))
            }
            Some([]) | None => Err(format!("unknown constructor '{raw}'")),
            Some(cs) => {
                if !qualified && let Some(c) = cs.iter().find(|c| c.module == self.module) {
                    return Ok(c.clone());
                }
                Err(format!("ambiguous constructor '{raw}'"))
            }
        }
    }

    fn lookup_pat_syn(&self, raw: &str) -> Option<PatSynInfo> {
        match self.scope.pat_syns.get(raw).map(Vec::as_slice) {
            _ if split_qual(raw).is_some() && self.scope.ctors.contains_key(raw) => None,
            Some([p]) => Some(p.clone()),
            Some(_) if split_qual(raw).is_some() => None,
            Some(ps) => ps.iter().find(|p| p.module == self.module).cloned(),
            None => None,
        }
    }

    fn lookup_type(&self, raw: &str) -> R<TypeEntity> {
        match self.scope.types.get(raw).map(Vec::as_slice) {
            Some([t]) => Ok(t.clone()),
            Some([]) | None => Err(format!("unknown type '{raw}'")),
            Some(ts) => {
                let own = ts.iter().find(|t| match t {
                    TypeEntity::Data { qual, .. } => {
                        qual.rsplit_once('.').map(|(m, _)| m) == Some(self.module.as_str())
                    }
                    _ => false,
                });
                own.filter(|_| split_qual(raw).is_none())
                    .cloned()
                    .ok_or_else(|| format!("ambiguous type '{raw}'"))
            }
        }
    }

    /// The qualified name of the class that `raw` names in the source. Types and classes
    /// share a namespace, and a declaration of this module does not hide an imported one.
    fn lookup_class(&self, raw: &str) -> R<String> {
        match self.scope.types.get(raw).map(Vec::as_slice) {
            None | Some([]) => Err(format!("unknown class '{raw}'")),
            Some([TypeEntity::Class { qual }]) => Ok(qual.clone()),
            Some([_]) => Err(format!("'{raw}' is not a class")),
            Some(ts) => {
                let names: Vec<&str> = ts
                    .iter()
                    .map(|t| match t {
                        TypeEntity::Data { qual, .. }
                        | TypeEntity::Synonym { qual, .. }
                        | TypeEntity::Class { qual }
                        | TypeEntity::Family { qual, .. } => qual.as_str(),
                    })
                    .collect();
                Err(format!("ambiguous class '{raw}': {}", names.join(", ")))
            }
        }
    }

    /// The class with the qualified name `qual`.
    fn class_info(&self, qual: &str) -> R<&ClassInfo> {
        self.new_classes
            .get(qual)
            .or_else(|| self.prog.classes.get(qual))
            .ok_or_else(|| format!("unknown class '{}'", class_display(qual)))
    }

    /// A constraint or an instance head, written as `what`, gives the class all its arguments.
    fn check_class_args(&self, node: &CstNode, class: &str, found: usize, what: &str) -> R<()> {
        let params = match self.own_class_params.get(class) {
            Some(n) => *n,
            None => self.class_info(class)?.params as usize,
        };
        if found == params {
            return Ok(());
        }
        let e = format!(
            "class '{}' takes {params} type argument{}, but '{what}' gives {found}",
            class_display(class),
            if params == 1 { "" } else { "s" },
        );
        Err(at_place(place(node), &e))
    }

    /// A class must not be its own superclass, whatever the types are.
    fn check_superclass_cycles<'a>(&self, mut classes: impl Iterator<Item = &'a str>) -> R<()> {
        classes.try_for_each(|class| {
            let mut seen = BTreeSet::new();
            let mut todo = vec![class.to_owned()];
            while let Some(c) = todo.pop() {
                for s in &self.class_info(&c)?.supers {
                    if s.class == class {
                        return Err(format!(
                            "superclass cycle for class '{}'",
                            class_display(class)
                        ));
                    }
                    if seen.insert(s.class.clone()) {
                        todo.push(s.class.clone());
                    }
                }
            }
            Ok(())
        })
    }

    fn instance(&self, i: usize) -> &InstInfo {
        let n = self.prog.instances.len();
        if i < n {
            &self.prog.instances[i]
        } else {
            &self.new_instances[i - n]
        }
    }

    fn record_type(&mut self, n: &CstNode, t: &Ty) {
        self.types_raw.push((key(n), t.clone()));
    }

    fn with_scope<T>(
        &mut self,
        binds: BTreeMap<String, LocalVar>,
        f: impl FnOnce(&mut Self) -> R<T>,
    ) -> R<T> {
        self.number_locals(binds.keys().cloned());
        self.locals.push(binds);
        let r = f(self);
        self.locals.pop();
        self.local_numbers.pop();
        r
    }

    /// The scope of the variables `binds` of the patterns that were just inferred, with the
    /// dictionaries that the patterns give.
    fn with_pattern_vars<T>(
        &mut self,
        binds: Vec<(String, Ty)>,
        f: impl FnOnce(&mut Self) -> R<T>,
    ) -> R<T> {
        let givens = std::mem::take(&mut self.pattern_givens);
        self.with_givens(&givens, |s| s.with_scope(mono_binds(binds)?, f))
    }

    /// Infers `pats` and their scope with `f`. The type variables that the patterns bring into
    /// scope must not be in a type from outside (ADR 0183). The names of the type variables in the
    /// annotations of `pats` are in scope up to the end of `f` (ADR 0300).
    fn with_patterns<T>(&mut self, pats: &[&CstNode], f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let outer_givens = std::mem::take(&mut self.pattern_givens);
        let outer_types = self.scoped_tvars.clone();
        let outer_binds = std::mem::replace(&mut self.binds_types, true);
        let outer = self.level;
        self.level += u32::from(self.may_open(pats));
        let r = f(self);
        self.level = outer;
        self.scoped_tvars = outer_types;
        self.binds_types = outer_binds;
        self.pattern_givens = outer_givens;
        r
    }

    /// [`Self::with_patterns`] for an expression of the type that `f` returns.
    fn with_patterns_in(&mut self, pats: &[&CstNode], f: impl FnOnce(&mut Self) -> R<Ty>) -> R<Ty> {
        if !self.may_open(pats) {
            return self.with_patterns(pats, f);
        }
        let result = self.fresh();
        let t = self.with_patterns(pats, f)?;
        self.unify_at(&result, &t, "the scope of a pattern")?;
        Ok(result)
    }

    /// Whether `pats` name an existential constructor.
    fn may_open(&self, pats: &[&CstNode]) -> bool {
        let mut names = BTreeSet::new();
        for p in pats {
            refs_in(p, &mut names);
        }
        names
            .iter()
            .any(|n| is_conname(n) && self.lookup_ctor(n).is_ok_and(|c| c.is_existential()))
    }

    /// Fails if patterns after `before` of `opened_patterns` are existential: the pattern
    /// `what` has no scope for their type variables.
    fn check_not_opened(&mut self, before: usize, what: &str) -> R<()> {
        if self.opened_patterns == before {
            return Ok(());
        }
        Err(format!(
            "{what} cannot match a constructor with type variables or a context of its own; use 'case'"
        ))
    }

    /// The type of the constructor `c` in a pattern of `node`. Its own type variables are new,
    /// and its constraints become assumptions.
    fn open_ctor(&mut self, node: &CstNode, c: &CtorInfo) -> Ty {
        let (ty, names, givens) = self.open_scheme(c);
        if c.is_existential() {
            self.opened_patterns += 1;
        }
        self.pattern_givens.extend(givens);
        if !names.is_empty() {
            self.pattern_dicts.insert(key(node), names);
        }
        ty
    }

    /// The type of a value that the constructor `c` built, and the parameters for its
    /// dictionaries with what they give.
    fn open_scheme(&mut self, c: &CtorInfo) -> (Ty, Vec<String>, Vec<Given>) {
        let known = c.scheme.ngen - c.hidden_vars;
        let vars: Vec<Ty> = (0..c.scheme.ngen)
            .map(|i| {
                if i < known {
                    self.fresh()
                } else {
                    self.fresh_rigid()
                }
            })
            .collect();
        self.uses_forall |= c.scheme.ty.has_forall();
        let (ty, preds) = Self::instantiate_at(&c.scheme, &vars);
        let mut names = Vec::new();
        let mut givens = Vec::new();
        for pred in preds {
            self.fresh_dict += 1;
            let name = format!("_pdict{}", self.fresh_dict);
            givens.push(Given {
                pred,
                dict: Dict::Param(name.clone()),
                last: false,
            });
            names.push(name);
        }
        (ty, names, givens)
    }

    /// Opens a scope that binds `names`, each with a number of its own.
    fn number_locals(&mut self, names: impl IntoIterator<Item = String>) {
        let mut numbers = BTreeMap::new();
        for n in names {
            numbers.insert(n, self.next_local_number);
            self.next_local_number += 1;
        }
        self.local_numbers.push(numbers);
    }
}

pub(crate) fn display_ty(t: &Ty) -> String {
    fn strip(t: &Ty) -> Ty {
        match t {
            Ty::Con(c) => Ty::Con(base_of(c).to_owned()),
            Ty::App(a, b) => tapp(strip(a), strip(b)),
            Ty::Forall(q) => q.map(&strip),
            t => t.clone(),
        }
    }
    strip(t).to_string()
}

// ---------------------------------------------------------------------------
// Type expressions
// ---------------------------------------------------------------------------

/// Converts type expressions with a map from type variable names to types.
struct TyConv<'a, 'p> {
    inf: &'a Infer<'p>,
    /// Nesting of `type_expr`: a `forall` below the top makes a quantified type.
    depth: usize,
    /// The number of names from `mark`.
    marks: usize,
    /// Whether `_` is a new variable.
    wild: bool,
    vars: BTreeMap<String, Ty>,
    /// Make a new variable for an unknown name (with `next`), or fail.
    allow_new: bool,
    next: Box<dyn FnMut() -> Ty + 'a>,
}

impl TyConv<'_, '_> {
    fn var(&mut self, name: &str) -> R<Ty> {
        if let Some(t) = self.vars.get(name) {
            return Ok(t.clone());
        }
        if !self.allow_new {
            return Err(format!("type variable '{name}' is not in scope"));
        }
        let t = (self.next)();
        self.vars.insert(name.to_owned(), t.clone());
        Ok(t)
    }

    /// A `TypeExpr`: `forall vs. ctx => a -> b`. Returns the context and the type. Below the
    /// top, and where no variable can be new, they are one quantified type instead.
    fn type_expr(&mut self, te: &CstNode) -> R<(Vec<Pred>, Ty)> {
        let quantifies = self.depth > 0 || !self.allow_new;
        let bound: Vec<String> = match te.child_rule("Forall") {
            Some(fa) if quantifies => fa
                .child_rules("TyParam")
                .iter()
                .filter_map(|p| p.child_rule("VarId").map(text))
                .collect(),
            _ => Vec::new(),
        };
        let mut marks: Vec<String> = bound.iter().map(|_| self.mark()).collect();
        let saved: Vec<(String, Option<Ty>)> = bound
            .iter()
            .zip(&marks)
            .map(|(v, m)| (v.clone(), self.vars.insert(v.clone(), tcon(m))))
            .collect();
        self.depth += 1;
        let r = self.type_expr_inner(te);
        self.depth -= 1;
        for (v, old) in saved {
            match old {
                Some(t) => self.vars.insert(v, t),
                None => self.vars.remove(&v),
            };
        }
        let (mut preds, mut ty) = r?;
        // `a -> forall b. t` is `forall b. a -> t`.
        if let Ty::Forall(q) = &ty
            && !(quantifies && marks.is_empty() && preds.is_empty())
        {
            let vars: Vec<Ty> = (0..q.nvars)
                .map(|_| {
                    if !quantifies {
                        return (self.next)();
                    }
                    let m = self.mark();
                    marks.push(m.clone());
                    Ty::Con(m)
                })
                .collect();
            let (t, more) = q.at(&vars);
            preds.extend(more);
            ty = t;
        }
        if quantifies && preds.iter().any(|p| p.class == EQUAL) {
            return Err("an equality in a quantified type is not supported (ADR 0183)".to_owned());
        }
        if quantifies && !(marks.is_empty() && preds.is_empty()) {
            return Ok((Vec::new(), Quantified::over(&marks, &preds, &ty)));
        }
        Ok((preds, ty))
    }

    /// A type constructor that stands for a variable of a `forall`.
    fn mark(&mut self) -> String {
        self.marks += 1;
        format!("forall {}", self.marks)
    }

    /// The function type `a -> r`. A `forall` of the result `r` comes before the arrow.
    fn arrow(a: Ty, r: Ty) -> Ty {
        match r {
            Ty::Forall(mut q) => {
                q.ty = fun(a, q.ty);
                Ty::Forall(q)
            }
            r => fun(a, r),
        }
    }

    /// Fails if a type of `args` is quantified: only functions and fields take one.
    fn no_quantified(&self, args: &[Ty]) -> R<()> {
        match args.iter().find(|t| matches!(t, Ty::Forall(_))) {
            Some(t) => Err(format!(
                "the quantified type '{}' cannot be an argument of a type (ImpredicativeTypes)",
                display_ty(t)
            )),
            None => Ok(()),
        }
    }

    fn type_expr_inner(&mut self, te: &CstNode) -> R<(Vec<Pred>, Ty)> {
        let mut apps: Vec<&CstNode> = Vec::new();
        let mut seps: Vec<String> = Vec::new();
        for c in &te.children {
            if c.is_token {
                let t = c.text.trim();
                if t == "->" || t == "=>" {
                    seps.push(t.to_owned());
                }
            } else if c.kind == "TypeApp" || c.kind == "TypeExpr" {
                apps.push(c);
            }
        }
        let ctx_end = seps.iter().rposition(|s| s == "=>").map_or(0, |i| i + 1);
        let mut preds = Vec::new();
        for a in &apps[..ctx_end] {
            preds.extend(self.context_app(a)?);
        }
        let tys = apps[ctx_end..]
            .iter()
            .map(|a| match a.kind.as_str() {
                "TypeExpr" => self.type_expr(a).map(|(_, t)| t),
                _ => self.type_app(a),
            })
            .collect::<R<Vec<_>>>()?;
        let ty = tys
            .into_iter()
            .rev()
            .reduce(|acc, t| Self::arrow(t, acc))
            .ok_or("empty type")?;
        Ok((preds, ty))
    }

    /// A context written as a type application: `C a` or `(C a, D b)`.
    fn context_app(&mut self, ta: &CstNode) -> R<Vec<Pred>> {
        if let Some(c) = ta.child_rule("ImplicitConstraint") {
            self.inf.require_implicit_params()?;
            let name = c
                .child_rule("ImplicitName")
                .ok_or("bad implicit constraint")?;
            let ty = self.atoms_type(&c.child_rules("TypeAtom"))?;
            return Ok(vec![Pred::new(&implicit_name(name)?, ty)]);
        }
        if let Some(p) = self.operator_constraint(ta)? {
            return Ok(vec![p]);
        }
        let atoms = ta.child_rules("TypeAtom");
        if atoms.len() == 1
            && let Some(_) = atoms[0].child_rule("LParen")
        {
            let tes = atoms[0].child_rules("TypeExpr");
            let mut out = Vec::new();
            for te in tes {
                for app in te.child_rules("TypeApp") {
                    out.extend(self.context_app(app)?);
                }
            }
            return Ok(out);
        }
        let Some(first) = atoms.first() else {
            return Ok(Vec::new());
        };
        let raw_class = text(first);
        let args = atoms[1..]
            .iter()
            .map(|a| self.type_atom(a))
            .collect::<R<Vec<_>>>()?;
        self.no_quantified(&args)?;
        if raw_class == EQUAL {
            return Ok(vec![Pred {
                class: raw_class,
                args,
            }]);
        }
        if base_of(&raw_class) == "HasCallStack"
            && args.is_empty()
            && self.inf.scope.types.contains_key(&raw_class)
        {
            return Ok(Vec::new());
        }
        let written: Vec<String> = atoms.iter().map(|a| text(a)).collect();
        self.named_constraints(first, &raw_class, args, &written.join(" "))
    }

    fn context(&mut self, ctx: &CstNode) -> R<Vec<Pred>> {
        if ctx.child_rule("LParen").is_some() {
            let mut out = Vec::new();
            for te in ctx.child_rules("TypeExpr") {
                for app in te.child_rules("TypeApp") {
                    out.extend(self.context_app(app)?);
                }
            }
            return Ok(out);
        }
        match ctx.child_rule("TypeApp") {
            Some(a) => self.context_app(a),
            None => Ok(Vec::new()),
        }
    }

    fn type_app(&mut self, ta: &CstNode) -> R<Ty> {
        match self.operator_type(ta)? {
            Some(t) => Ok(t),
            None => self.atoms_type(&ta.child_rules("TypeAtom")),
        }
    }

    /// The first of `atoms` at the others.
    fn atoms_type(&mut self, atoms: &[&CstNode]) -> R<Ty> {
        let Some((first, args)) = atoms.split_first() else {
            return Err("empty type application".to_owned());
        };
        let args = args
            .iter()
            .map(|a| match self.class_argument(a)? {
                Some(t) => Ok(t),
                None => self.type_atom(a),
            })
            .collect::<R<Vec<_>>>()?;
        self.no_quantified(&args)?;
        if let Some(q) = first.child_rule("QConId") {
            return self.named_type(&text(q), args);
        }
        let head = self.type_atom(first)?;
        Ok(tapps(head, args))
    }

    fn con_app(&mut self, raw: &str, args: Vec<Ty>) -> R<Ty> {
        // A name that no type has can be that of a constructor.
        if !self.inf.scope.types.contains_key(raw)
            && let Ok(t) = self.promoted(raw)
        {
            return Ok(tapps(t, args));
        }
        match self.inf.lookup_type(raw)? {
            TypeEntity::Data { qual, .. } => Ok(tapps(Ty::Con(qual), args)),
            TypeEntity::Synonym { params, rhs, .. } => {
                constraints::check_type_synonym(raw, &rhs)?;
                if args.len() < params {
                    return Err(format!("type synonym '{raw}' needs {params} arguments"));
                }
                let (now, rest) = args.split_at(params);
                let expanded = rhs.map_gen(&|i| now[i as usize].clone());
                Ok(tapps(expanded, rest.to_vec()))
            }
            TypeEntity::Class { .. } => Err(format!("class '{raw}' used as a type")),
            TypeEntity::Family { qual, arity, .. } => {
                if args.len() < arity {
                    return Err(format!("type family '{raw}' needs {arity} arguments"));
                }
                Ok(tapps(Ty::Con(qual), args))
            }
        }
    }

    fn type_atom(&mut self, at: &CstNode) -> R<Ty> {
        if let Some(t) = self.kind_atom(at)? {
            return Ok(t);
        }
        if let Some(q) = at.child_rule("QConId") {
            return self.con_app(&text(q), Vec::new());
        }
        if let Some(v) = at.child_rule("VarId") {
            return self.var(&text(v));
        }
        if let Some(ut) = at.child_rule("UnboxedType") {
            let bars = ut
                .children
                .iter()
                .filter(|c| c.is_token && c.text.trim() == "|")
                .count();
            let ts = ut
                .child_rules("TypeExpr")
                .iter()
                .map(|te| self.type_expr(te).map(|(_, t)| t))
                .collect::<R<Vec<_>>>()?;
            self.no_quantified(&ts)?;
            return Ok(if bars > 0 { usum(ts) } else { utuple(ts) });
        }
        if at.child_rule("LBrack").is_some() {
            let Some(te) = at.child_rule("TypeExpr") else {
                return Ok(tcon("[]"));
            };
            let (_, t) = self.type_expr(te)?;
            self.no_quantified(std::slice::from_ref(&t))?;
            return Ok(list(t));
        }
        if at.child_rule("Underscore").is_some() {
            if !self.wild {
                return Err("'_' can only stand for a type in a type argument".to_owned());
            }
            return Ok((self.next)());
        }
        if at.has_token("->") {
            return Ok(tcon("->"));
        }
        let commas = at.child_rules("Comma").len();
        let tes = at.child_rules("TypeExpr");
        if tes.is_empty() {
            return Ok(if commas > 0 {
                tcon(&format!("({})", ",".repeat(commas)))
            } else {
                tcon("()")
            });
        }
        let ts = tes
            .iter()
            .map(|te| self.type_expr(te).map(|(_, t)| t))
            .collect::<R<Vec<_>>>()?;
        if ts.len() > 1 {
            self.no_quantified(&ts)?;
        }
        Ok(tuple(ts))
    }
}

/// Replaces the variables `order` of a type by `Gen(first)` and so on.
fn gen_over(t: &Ty, first: u32, order: &[u32]) -> Ty {
    match t {
        Ty::Var(v) => match order.iter().position(|w| w == v) {
            Some(i) => Ty::Gen(first + i as u32),
            None => t.clone(),
        },
        Ty::App(a, b) => tapp(gen_over(a, first, order), gen_over(b, first, order)),
        Ty::Forall(q) => q.map(&|t| gen_over(t, first, order)),
        t => t.clone(),
    }
}

/// One-way matching of an instance head (with `Gen`) against a type.
fn match_head(pat: &Ty, t: &Ty, sub: &mut BTreeMap<u32, Ty>) -> bool {
    match (pat, t) {
        (Ty::Gen(i), _) => match sub.get(i) {
            Some(prev) => prev == t,
            None => {
                sub.insert(*i, t.clone());
                true
            }
        },
        (Ty::Con(a), Ty::Con(b)) => a == b,
        (Ty::App(f1, a1), Ty::App(f2, a2)) => match_head(f1, f2, sub) && match_head(a1, a2, sub),
        (Ty::Bound(..), Ty::Bound(..)) => pat == t,
        (Ty::Forall(p), Ty::Forall(q)) => {
            let classes = |q: &Quantified| -> Vec<String> {
                q.preds.iter().map(|p| p.class.clone()).collect()
            };
            p.nvars == q.nvars
                && classes(p) == classes(q)
                && p.types().zip(q.types()).all(|(p, t)| match_head(p, t, sub))
        }
        _ => false,
    }
}

pub(crate) fn match_heads(pats: &[Ty], ts: &[Ty], sub: &mut BTreeMap<u32, Ty>) -> bool {
    pats.len() == ts.len() && pats.iter().zip(ts).all(|(p, t)| match_head(p, t, sub))
}

/// Whether `special` is `general` at some types.
fn is_instance_of(special: &[Ty], general: &[Ty]) -> bool {
    match_heads(general, special, &mut BTreeMap::new())
}

/// An instance of the class of a constraint, for `choose_instance`.
#[derive(Clone, Copy)]
pub(crate) struct Candidate<'a> {
    pub id: usize,
    pub heads: &'a [Ty],
    pub overlap: Overlap,
}

/// The instance for a constraint (ADR 0221).
pub(crate) enum Choice {
    /// The instance, with the types of the variables of its head.
    One(usize, BTreeMap<u32, Ty>),
    None,
    /// It depends on type variables that are not decided yet.
    Later,
    /// The instances among which there is no choice.
    Overlapping(Vec<usize>),
}

/// Chooses the instance for a constraint at `args`, by the rules of the GHC User's Guide.
/// `open` says whether `args` has type variables that are not decided yet.
pub(crate) fn choose_instance(candidates: &[Candidate], args: &[Ty], open: bool) -> Choice {
    let mut matching: Vec<(&Candidate, BTreeMap<u32, Ty>)> = Vec::new();
    let mut others = Vec::new();
    for c in candidates {
        let mut sub = BTreeMap::new();
        if match_heads(c.heads, args, &mut sub) {
            matching.push((c, sub));
        } else {
            others.push(c);
        }
    }
    let overlapped: Vec<usize> = matching
        .iter()
        .filter(|(x, _)| {
            matching.iter().any(|(y, _)| {
                (x.overlap.may_be_overlapped() || y.overlap.may_overlap())
                    && is_instance_of(y.heads, x.heads)
                    && !is_instance_of(x.heads, y.heads)
            })
        })
        .map(|(x, _)| x.id)
        .collect();
    matching.retain(|(x, _)| !overlapped.contains(&x.id));
    let is_coherent = |c: &Candidate| c.overlap != Overlap::Incoherent;
    let coherent = matching.iter().filter(|(c, _)| is_coherent(c)).count();
    if coherent == 0 && !matching.is_empty() {
        let (c, sub) = matching.swap_remove(0);
        return Choice::One(c.id, sub);
    }
    let mut later = others
        .into_iter()
        .filter(|c| is_coherent(c) && could_match(c.heads, args, &|_| true))
        .peekable();
    if open && later.peek().is_some() {
        return Choice::Later;
    }
    if coherent == 0 {
        return Choice::None;
    }
    if coherent == 1 && later.peek().is_none() {
        matching.retain(|(c, _)| is_coherent(c));
        let (c, sub) = matching.swap_remove(0);
        return Choice::One(c.id, sub);
    }
    let mut ids: Vec<usize> = matching
        .iter()
        .map(|(c, _)| c.id)
        .chain(later.map(|c| c.id))
        .collect();
    ids.sort_unstable();
    Choice::Overlapping(ids)
}

/// The context of an instance at the types of the match.
pub(crate) fn instance_context(context: &[Pred], sub: &BTreeMap<u32, Ty>) -> Vec<Pred> {
    context
        .iter()
        .map(|c| c.map(|t| t.map_gen(&|g| sub.get(&g).cloned().unwrap_or(Ty::Gen(g)))))
        .collect()
}

/// Whether some types for the `Gen` of `heads` and for the variables of `args` that `may_change`
/// make the two lists equal.
fn could_match(heads: &[Ty], args: &[Ty], may_change: &dyn Fn(u32) -> bool) -> bool {
    type Sub = Vec<(Ty, Ty)>;
    fn walk(t: &Ty, sub: &Sub) -> Ty {
        let mut t = t.clone();
        while let Some((_, u)) = sub.iter().find(|(v, _)| *v == t) {
            t = u.clone();
        }
        t
    }
    fn occurs(v: &Ty, t: &Ty, sub: &Sub) -> bool {
        match walk(t, sub) {
            Ty::App(a, b) => occurs(v, &a, sub) || occurs(v, &b, sub),
            t => t == *v,
        }
    }
    fn go(a: &Ty, b: &Ty, sub: &mut Sub, may_change: &dyn Fn(u32) -> bool) -> bool {
        let is_open = |t: &Ty| match t {
            Ty::Gen(_) => true,
            Ty::Var(v) => may_change(*v),
            _ => false,
        };
        let (a, b) = (walk(a, sub), walk(b, sub));
        if a == b {
            return true;
        }
        if is_open(&a) || is_open(&b) {
            let (v, t) = if is_open(&a) { (a, b) } else { (b, a) };
            let free = !occurs(&v, &t, sub);
            sub.push((v, t));
            return free;
        }
        match (&a, &b) {
            (Ty::App(f, x), Ty::App(g, y)) => {
                go(f, g, sub, may_change) && go(x, y, sub, may_change)
            }
            _ => false,
        }
    }
    let mut sub = Vec::new();
    heads.len() == args.len()
        && heads
            .iter()
            .zip(args)
            .all(|(a, b)| go(a, b, &mut sub, may_change))
}

/// How many instances the solver follows from a constraint of the source, as GHC does.
const MAX_SOLVE_DEPTH: usize = 200;

/// How many type nodes a constraint may have.
const MAX_CONSTRAINT_SIZE: usize = 20_000;

/// How many constraints one constraint of the source may lead to.
const MAX_CONSTRAINTS: usize = 20_000;

fn pred_size(p: &Pred) -> usize {
    fn size(t: &Ty) -> usize {
        match t {
            Ty::App(a, b) => size(a) + size(b),
            _ => 1,
        }
    }
    p.args.iter().map(size).sum()
}

/// The classes other than the numeric ones that defaulting allows: `standardClassKeys` of
/// `GHC.Builtin.Names` in GHC 9.10.3, without the classes of the package `random`.
const STANDARD_CLASSES: &[&str] = &[
    "Prelude.Eq",
    "Prelude.Ord",
    "Prelude.Enum",
    "GHC.Ix.Ix",
    "Prelude.Bounded",
    "Prelude.Show",
    "Prelude.Read",
    "Prelude.Functor",
    "Prelude.Monad",
    "GHC.Internal.Base.MonadPlus",
    "Prelude.MonadFail",
    "Prelude.Semigroup",
    "Prelude.Monoid",
    "Data.String.IsString",
    "Prelude.Applicative",
    "Prelude.Foldable",
    "Prelude.Traversable",
    "GHC.Internal.Base.Alternative",
];

const NUMERIC_CLASSES: &[&str] = &[
    "Prelude.Num",
    "Prelude.Integral",
    "Prelude.Fractional",
    "Prelude.Floating",
    "Prelude.Real",
    "Prelude.RealFrac",
    "Prelude.RealFloat",
];

// ---------------------------------------------------------------------------
// Solving
// ---------------------------------------------------------------------------

impl Infer<'_> {
    /// Superclass closure of a given: every predicate it entails, with evidence.
    fn given_closure(&self, g: &Given) -> Vec<Given> {
        let mut out = vec![Given {
            last: false,
            ..g.clone()
        }];
        let mut i = 0;
        while i < out.len() {
            let cur = out[i].clone();
            if let Ok(ci) = self.class_info(&cur.pred.class) {
                for (index, s) in ci.supers.iter().enumerate() {
                    let pred = s.map(|t| t.map_gen(&|g| cur.pred.args[g as usize].clone()));
                    if !out.iter().any(|o| o.pred == pred) {
                        out.push(Given {
                            pred,
                            dict: Dict::Super {
                                dict: Box::new(cur.dict.clone()),
                                class: cur.pred.class.clone(),
                                index,
                            },
                            last: g.last,
                        });
                    }
                }
            }
            i += 1;
        }
        out
    }

    /// The assumptions of `scope`, those of inner scopes first.
    fn givens_of(&self, scope: usize) -> impl Iterator<Item = &Given> {
        std::iter::successors(Some(scope), |s| self.given_scopes[*s].parent)
            .flat_map(|s| &self.given_scopes[s].givens)
    }

    /// The assumption that is the constraint `p`, among those with this value of `last`.
    fn given_dict(&self, scope: usize, p: &Pred, last: bool) -> Option<Dict> {
        self.givens_of(scope)
            .find(|g| g.last == last && g.pred.class == p.class && self.zonk_pred(&g.pred) == *p)
            .map(|g| g.dict.clone())
    }

    /// Whether some types for the undecided variables of `p` make it an assumption.
    fn may_be_given(&self, scope: usize, p: &Pred) -> bool {
        self.givens_of(scope).any(|g| {
            !g.last
                && g.pred.class == p.class
                && could_match(&self.zonk_pred(&g.pred).args, &p.args, &|v| {
                    !self.rigid[v as usize]
                })
        })
    }

    /// Whether the code around `level` can still make an assumption of `scope` the constraint
    /// `p`, which has no undecided variables: in `Gift k :: Gift a r`, the type of the
    /// constructor gives `k` an assumption on a type that only the annotation decides.
    fn waits_for_given(&self, scope: usize, p: &Pred, level: u32) -> bool {
        self.may_be_given(scope, p)
            && self.givens_of(scope).any(|g| {
                g.pred.class == p.class
                    && self
                        .flexible_vars(&self.zonk_pred(&g.pred))
                        .iter()
                        .any(|v| self.levels[*v as usize] <= level)
            })
    }

    fn instances_of(&self, class: &str) -> impl Iterator<Item = usize> {
        self.class_instances
            .get(class)
            .into_iter()
            .flatten()
            .copied()
    }

    /// The instance for `p`, whose types are decided as far as `open` says.
    fn choose(&self, p: &Pred, open: bool) -> Choice {
        let candidates: Vec<Candidate> = self
            .instances_of(&p.class)
            .map(|id| {
                let i = self.instance(id);
                Candidate {
                    id,
                    heads: &i.heads,
                    overlap: i.overlap,
                }
            })
            .collect();
        choose_instance(&candidates, &p.args, open)
    }

    /// The type variables of `p` that are not decided yet, those of the head types first.
    fn flexible_vars(&self, p: &Pred) -> Vec<u32> {
        let mut vs = Vec::new();
        for t in &p.args {
            t.vars(&mut vs);
        }
        vs.retain(|v| !self.rigid[*v as usize]);
        vs
    }

    /// The constraint that `w` comes from, if it is `p`: `p` needs its own dictionary.
    fn enclosing(&self, w: &Wanted, p: &Pred) -> Option<usize> {
        std::iter::successors(self.evidence[w.id].parent, |i| self.evidence[*i].parent).find(|i| {
            self.evidence[*i].pred.class == p.class && self.zonk_pred(&self.evidence[*i].pred) == *p
        })
    }

    /// Solves the wanted constraints above `level`. Constraints on generalizable
    /// variables (level above `level`, in `quantify`) become dictionary parameters, and their
    /// other variables become generalizable; others with variables at or below `level` are
    /// deferred.
    fn solve(
        &mut self,
        level: u32,
        quantify: &[u32],
        params: &mut Vec<(Pred, String)>,
        allow_params: bool,
    ) -> R<()> {
        self.solve_or_defer(level, Some(quantify), params, allow_params)
    }

    /// `solve`, or without `quantify`, defers every constraint that has undecided variables:
    /// the binding is not generalized, so the code around it can still decide them.
    fn solve_or_defer(
        &mut self,
        level: u32,
        quantify: Option<&[u32]>,
        params: &mut Vec<(Pred, String)>,
        allow_params: bool,
    ) -> R<()> {
        let defers = quantify.is_none();
        let mut quantify = quantify.unwrap_or_default().to_vec();
        loop {
            let (now, keep): (Vec<Wanted>, Vec<Wanted>) =
                self.wanted.drain(..).partition(|w| w.level > level);
            self.wanted = keep;
            if now.is_empty() {
                return Ok(());
            }
            let mut progressed = false;
            let mut stuck = Vec::new();
            for w in now {
                if self.failed.contains_key(&w.root) {
                    continue;
                }
                let here = std::mem::replace(&mut self.given_scope, w.scope);
                let p = self.zonk_pred(&self.evidence[w.id].pred);
                let flex = self.flexible_vars(&p);
                progressed |= !flex.is_empty() && self.want_superclass_equalities(&w, &p);
                let solved = self.solve_one(&w, &p, &flex);
                self.given_scope = here;
                let error = match solved {
                    Ok(true) => {
                        progressed = true;
                        continue;
                    }
                    Ok(false) => None,
                    Err(_) if flex.is_empty() && self.waits_for_given(w.scope, &p, level) => {
                        self.wanted.push(Wanted { level, ..w });
                        continue;
                    }
                    Err(e) => Some(e),
                };
                stuck.push(Stuck {
                    wanted: w,
                    pred: p,
                    flex,
                    error,
                });
            }
            if stuck
                .iter()
                .any(|s| self.dependent_classes.contains(&s.pred.class))
            {
                if progressed || self.improve(&stuck) {
                    // Dependencies may still decide type variables of the others.
                    let rest = std::mem::take(&mut self.wanted);
                    self.wanted = stuck.into_iter().map(|s| s.wanted).chain(rest).collect();
                    continue;
                }
                if !quantify.is_empty() {
                    self.keep_determined(&stuck, level, &mut quantify, allow_params);
                }
            }
            let mut ambiguous = Vec::new();
            for s in stuck {
                let (w, p, flex) = (s.wanted, s.pred, s.flex);
                if let Some(e) = s.error {
                    self.fail(&w, e);
                    progressed = true;
                    continue;
                }
                if self.failed.contains_key(&w.root) {
                    continue;
                }
                // The type of a binding does not have the equalities that only a scope in it
                // could decide.
                let allow_params =
                    allow_params && (p.class != EQUAL || self.closed_level(w.scope).is_none());
                let generalized = flex.iter().any(|v| defers || quantify.contains(v));
                if generalized && allow_params && !self.has_inner_rigid(&p, level) {
                    for v in flex {
                        if self.levels[v as usize] > level && !quantify.contains(&v) {
                            quantify.push(v);
                        }
                    }
                    let name = match params.iter().find(|(q, _)| *q == p) {
                        Some((_, n)) => n.clone(),
                        None => {
                            self.fresh_dict += 1;
                            let n = format!("_dict{}", self.fresh_dict);
                            params.push((p, n.clone()));
                            n
                        }
                    };
                    self.evidence[w.id].ev = Some(Ev::Dict(Dict::Param(name)));
                    progressed = true;
                } else if generalized {
                    // Not generalized: the variables stay monomorphic.
                    for v in flex {
                        let l = &mut self.levels[v as usize];
                        *l = level.min(*l);
                    }
                    self.wanted.push(Wanted { level, ..w });
                } else if flex.iter().any(|v| self.levels[*v as usize] <= level) {
                    self.wanted.push(Wanted { level, ..w });
                } else {
                    ambiguous.push(w);
                }
            }
            if !ambiguous.is_empty() {
                if !progressed {
                    self.default_ambiguous(&ambiguous);
                }
                self.wanted.extend(ambiguous);
            }
        }
    }

    /// Whether `p` has a type variable of a signature inside the binding of `level`.
    fn has_inner_rigid(&self, p: &Pred, level: u32) -> bool {
        let mut vs = Vec::new();
        for t in &p.args {
            t.vars(&mut vs);
        }
        vs.iter()
            .any(|v| self.rigid[*v as usize] && self.levels[*v as usize] > level)
    }

    /// Solves `w`, which is `p` with the undecided variables `flex`, from the assumptions or
    /// with an instance. `false` if that has to wait for the variables. A constraint that is
    /// over the limits is done, too.
    fn solve_one(&mut self, w: &Wanted, p: &Pred, flex: &[u32]) -> R<bool> {
        if p.class.starts_with('?') {
            let given = self
                .givens_of(w.scope)
                .find(|g| g.pred.class == p.class)
                .cloned();
            let Some(given) = given else {
                return Err(format!("unbound implicit parameter {}", p.class));
            };
            self.unify(&p.args[0], &given.pred.args[0])?;
            self.evidence[w.id].ev = Some(Ev::Dict(given.dict));
            return Ok(true);
        }
        if p.class == EQUAL {
            return self.solve_equality(w, p);
        }
        // As in GHC, an assumption on a literal comes before the dictionary of the literal.
        if let Some(d) = self
            .given_dict(w.scope, p, false)
            .or_else(|| kinds::known_literal(p))
        {
            self.evidence[w.id].ev = Some(Ev::Dict(d));
            return Ok(true);
        }
        let same = if flex.is_empty() {
            self.solved.get(&(w.scope, p.clone())).copied()
        } else {
            self.enclosing(w, p)
        };
        if let Some(id) = same {
            self.evidence[w.id].ev = Some(Ev::Same(id));
            return Ok(true);
        }
        if let Err(e) = self.check_limits(w, p) {
            self.fail(w, e);
            return Ok(true);
        }
        if !flex.is_empty()
            && (self.may_be_given(w.scope, p) || p.args.iter().any(|t| self.waits_for_family(t)))
        {
            return Ok(false);
        }
        let choice = self.choose(p, !flex.is_empty());
        if let Choice::One(inst, mut sub) = choice {
            for g in 0..self.instance(inst).ngen {
                if let std::collections::btree_map::Entry::Vacant(e) = sub.entry(g) {
                    // The variable is only in the context.
                    e.insert(self.fresh_at(w.level));
                }
            }
            for (a, b) in self.instance(inst).equalities.clone() {
                let at = |t: &Ty| t.map_gen(&|g| sub[&g].clone());
                let id = self.new_evidence(equality(at(&a), at(&b)), Some(w.id));
                self.wanted.push(Wanted {
                    id,
                    depth: w.depth + 1,
                    ..*w
                });
            }
            let context = instance_context(&self.instance(inst).context, &sub);
            *self.led_to.entry(w.root).or_default() += context.len();
            let subs = context
                .into_iter()
                .map(|c| {
                    let id = self.new_evidence(c, Some(w.id));
                    self.wanted.push(Wanted {
                        id,
                        depth: w.depth + 1,
                        ..*w
                    });
                    id
                })
                .collect();
            self.evidence[w.id].ev = Some(Ev::Inst(inst, subs));
            if flex.is_empty() {
                self.solved.insert((w.scope, p.clone()), w.id);
            }
            return Ok(true);
        }
        if matches!(choice, Choice::Later) {
            return Ok(false);
        }
        if let Some(d) = self.given_dict(w.scope, p, true) {
            self.evidence[w.id].ev = Some(Ev::Dict(d));
            return Ok(true);
        }
        let heads: Vec<Ty> = p.args.iter().map(|t| t.spine().0.clone()).collect();
        let is_flex = |t: &Ty| matches!(t, Ty::Var(v) if flex.contains(v));
        match choice {
            Choice::Overlapping(ids) => Err(format!(
                "overlapping instances for '{}': {}",
                display_pred(p),
                ids.iter()
                    .map(|i| {
                        let i = self.instance(*i);
                        display_constraint(&i.class, &i.heads)
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            // A class without instances so far: the constraint may still become an assumption.
            _ if heads.iter().any(is_flex) => Ok(false),
            _ if heads.iter().any(|t| matches!(t, Ty::Var(_))) => Err(format!(
                "could not deduce '{}' from the context of the signature",
                display_pred(p)
            )),
            _ => Err(format!("no instance for '{}'", display_pred(p))),
        }
    }

    /// The limits that make the solver stop for every input (ADR 0221).
    fn check_limits(&self, w: &Wanted, p: &Pred) -> R<()> {
        let excess = if w.depth > MAX_SOLVE_DEPTH {
            format!("goes deeper than {MAX_SOLVE_DEPTH}")
        } else if pred_size(p) > MAX_CONSTRAINT_SIZE {
            "needs too large a type".to_owned()
        } else if self
            .led_to
            .get(&w.root)
            .is_some_and(|n| *n > MAX_CONSTRAINTS)
        {
            "needs too many constraints".to_owned()
        } else {
            return Ok(());
        };
        Err(self.limit_error(w.root, &excess))
    }

    fn limit_error(&self, id: usize, excess: &str) -> String {
        let p = self.zonk_pred(&self.evidence[id].pred);
        format!("solving '{}' {excess}", display_pred(&p))
    }

    fn zonk_pred(&self, p: &Pred) -> Pred {
        p.map(|t| self.zonk(t))
    }

    /// Whether defaulting may choose a type for a variable with the constraints `classes`.
    fn has_defaulted_classes(&self, classes: &[String]) -> bool {
        let is_string =
            |c: &str| c == "Data.String.IsString" && self.extensions.is_on("OverloadedStrings");
        classes
            .iter()
            .any(|c| NUMERIC_CLASSES.contains(&c.as_str()) || is_string(c))
            && classes.iter().all(|c| {
                NUMERIC_CLASSES.contains(&c.as_str()) || STANDARD_CLASSES.contains(&c.as_str())
            })
    }

    /// The first default type that is an instance of all of `classes`.
    fn default_type(&self, classes: &[String]) -> Option<Ty> {
        let has = |t: &Ty, c: &str| {
            matches!(
                self.choose(&Pred::new(c, t.clone()), false),
                Choice::One(..)
            )
        };
        self.defaults
            .iter()
            .find(|t| classes.iter().all(|c| has(t, c)))
            .cloned()
    }

    /// Haskell defaulting: a variable constrained by a numeric class and only by standard
    /// classes becomes the first type of the `default` declaration that has the instances. A
    /// variable of a constraint other than `C a` has no default.
    fn default_ambiguous(&mut self, ws: &[Wanted]) {
        let mut by_var: BTreeMap<u32, Vec<(Wanted, String)>> = BTreeMap::new();
        let mut other: Vec<(Wanted, Pred, Vec<u32>)> = Vec::new();
        for w in ws {
            let p = self.zonk_pred(&self.evidence[w.id].pred);
            match p.args.as_slice() {
                [Ty::Var(v)] => by_var.entry(*v).or_default().push((*w, p.class.clone())),
                _ => {
                    let vs = self.flexible_vars(&p);
                    other.push((*w, p, vs));
                }
            }
        }
        let mut chosen = false;
        for (v, constraints) in by_var {
            let classes: Vec<String> = constraints.iter().map(|(_, c)| c.clone()).collect();
            let blocked = other.iter().find(|(_, _, vs)| vs.contains(&v));
            let error = if !self.has_defaulted_classes(&classes) || blocked.is_some() {
                let mut names = class_list(&classes);
                if let Some((_, p, _)) = blocked {
                    names = format!("{names}, {}", display_pred(p));
                }
                format!("ambiguous type variable: cannot choose an instance for '{names}'")
            } else if let Some(t) = self.default_type(&classes) {
                self.subst[v as usize] = Some(t);
                chosen = true;
                continue;
            } else {
                format!(
                    "ambiguous type variable: no default for '{}'",
                    class_list(&classes)
                )
            };
            for (w, _) in &constraints {
                self.fail(w, error.clone());
            }
        }
        if !chosen {
            for (w, p, _) in &other {
                let e = if p.class == EQUAL {
                    format!("could not decide whether '{}' holds", display_pred(p))
                } else {
                    format!(
                        "ambiguous type variable: cannot choose an instance for '{}'",
                        display_pred(p)
                    )
                };
                self.fail(w, e);
            }
        }
    }

    /// `w` cannot be solved.
    fn fail(&mut self, w: &Wanted, e: String) {
        self.failed.entry(w.root).or_insert((w.place, e));
    }

    /// Adds `note` to the errors of the constraints from number `start` on.
    fn note_failures(&mut self, start: usize, note: &str) {
        for (_, e) in self.failed.range_mut(start..).map(|(_, f)| f) {
            e.push_str(note);
        }
    }

    /// The result `r` of a top-level group, or the first error in the source of a constraint.
    fn first_failure(&self, r: R<()>) -> R<()> {
        self.check_reductions()?;
        match self.failed.values().min() {
            Some((place, e)) => Err(at_place(*place, e)),
            None => r,
        }
    }

    fn finalize(&self, id: usize) -> R<Dict> {
        let mut path = Vec::new();
        self.dict_of(id, &mut path, &mut 0)
    }

    /// The dictionary of the constraint `id`. `path` has the constraints whose dictionaries
    /// contain it, and whether they are needed again inside.
    fn dict_of(&self, id: usize, path: &mut Vec<(usize, bool)>, size: &mut usize) -> R<Dict> {
        let rec_name = |depth: usize| format!("_rec{depth}");
        match &self.evidence[id].ev {
            Some(Ev::Dict(d)) => match d {
                Dict::Param(n) if self.fixed_params.contains_key(n) => {
                    self.dict_of(self.fixed_params[n], path, size)
                }
                _ => Ok(d.clone()),
            },
            Some(Ev::Same(other)) => self.dict_of(*other, path, size),
            Some(Ev::Inst(inst, subs)) => {
                if let Some(depth) = path.iter().position(|(i, _)| *i == id) {
                    path[depth].1 = true;
                    return Ok(Dict::Param(rec_name(depth)));
                }
                *size += 1;
                if *size > MAX_CONSTRAINTS {
                    let root = path.first().map_or(id, |(i, _)| *i);
                    return Err(self.limit_error(root, "needs too many constraints"));
                }
                path.push((id, false));
                let args = subs
                    .iter()
                    .map(|s| self.dict_of(*s, path, size))
                    .collect::<R<Vec<_>>>()?;
                let recursive = path.pop().is_some_and(|(_, again)| again);
                let dict = Dict::Inst { inst: *inst, args };
                Ok(if recursive {
                    Dict::Rec {
                        name: rec_name(path.len()),
                        dict: Box::new(dict),
                    }
                } else {
                    dict
                })
            }
            None => Err("unresolved class constraint".to_owned()),
        }
    }
}

fn display_pred(p: &Pred) -> String {
    if let (EQUAL, [a, b]) = (p.class.as_str(), &p.args[..]) {
        return format!("{} ~ {}", display_ty(a), display_ty(b));
    }
    display_constraint(&p.class, &p.args)
}

/// A class at types, without the modules of the types.
fn display_constraint(class: &str, args: &[Ty]) -> String {
    args.iter()
        .map(|t| {
            let s = display_ty(t);
            if s.contains(' ') && !s.starts_with('[') && !s.starts_with('(') {
                format!("({s})")
            } else {
                s
            }
        })
        .fold(class_display(class).to_owned(), |acc, t| {
            format!("{acc} {t}")
        })
}

// ---------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------

impl Infer<'_> {
    fn expr(&mut self, e: &CstNode) -> R<Ty> {
        let oe = e.child_rule("OpExpr").ok_or("empty expression")?;
        let t = self.op_expr(oe)?;
        if let Some(te) = e.child_rule("TypeExpr") {
            let (_, ann) = self.convert_free(te)?;
            self.unify_at(&ann, &t, "a type annotation")?;
        }
        self.record_type(e, &t);
        Ok(t)
    }

    /// Converts an annotation type: its variables are fresh unification variables.
    fn convert_free(&mut self, te: &CstNode) -> R<(Vec<Pred>, Ty)> {
        let (preds, t, _) = self.convert_with_vars(te)?;
        Ok((preds, t))
    }

    /// [`Self::convert_free`], also with the type variables of the annotation and of the scope.
    fn convert_with_vars(&mut self, te: &CstNode) -> R<(Vec<Pred>, Ty, BTreeMap<String, Ty>)> {
        let n = self.subst.len();
        let mut pending: Vec<u32> = Vec::new();
        let (preds, t, mut vars) = {
            let counter = std::cell::Cell::new(n as u32);
            let pend = std::cell::RefCell::new(&mut pending);
            let mut conv = TyConv {
                inf: self,
                depth: 0,
                marks: 0,
                wild: false,
                vars: self.scoped_tvars.clone(),
                allow_new: true,
                next: Box::new(|| {
                    let v = counter.get();
                    counter.set(v + 1);
                    pend.borrow_mut().push(v);
                    Ty::Var(v)
                }),
            };
            let (preds, t) = conv.type_expr(te)?;
            (preds, t, conv.vars)
        };
        for v in te.child_rule("Forall").map(forall_vars).unwrap_or_default() {
            vars.remove(&v);
        }
        for _ in &pending {
            self.fresh();
        }
        self.uses_forall |= t.has_forall();
        let (preds, equalities) = split_equalities(preds);
        for (a, b) in equalities {
            self.unify_at(&a, &b, "a type annotation")?;
        }
        Ok((preds, t, vars))
    }

    fn op_expr(&mut self, oe: &CstNode) -> R<Ty> {
        let nts = oe.child_rules("NegTerm");
        let ops = op_nodes(oe);
        self.op_seq(&nts, &ops)
    }

    /// The operands `nts` with the operators `ops` between them.
    fn op_seq(&mut self, nts: &[&CstNode], ops: &[&CstNode]) -> R<Ty> {
        if let [nt] = nts[..] {
            let t = self.app_expr(nt.child_rule("AppExpr").ok_or("empty term")?)?;
            if is_negated(nt) {
                self.negated(nt, &t);
            }
            return Ok(t);
        }
        self.hint = None;
        let mut terms = Vec::with_capacity(nts.len());
        for nt in nts {
            let ae = nt.child_rule("AppExpr").ok_or("empty term")?;
            terms.push(self.app_expr(ae)?);
            // `f $ e` is checked like `f e`. All that follows is `e`, because no operator
            // binds more loosely.
            if self.uses_forall && terms.len() == 1 && !is_negated(nt) && self.is_apply(ops[0]) {
                let f = terms.remove(0);
                let (op, _) = self.op_occ(ops[0], ops[0])?;
                let what = "operator '$'";
                let rest = |s: &mut Self| s.op_seq(&nts[1..], &ops[1..]);
                return self.apply(
                    &f,
                    || key(ops[0]),
                    what,
                    rest,
                    |s, t| {
                        let res = s.fresh();
                        s.unify(&op, &funs(vec![f.clone(), t], res.clone()))
                            .map_err(|e| format!("{e} in {what}"))?;
                        Ok(res)
                    },
                );
            }
        }
        let mut op_tys = Vec::with_capacity(ops.len());
        let fixities = op_fixities_of(ops, |o| {
            let (t, fixity) = self.op_occ(o, o)?;
            op_tys.push(t);
            Ok(fixity)
        })?;
        let neg: Vec<bool> = nts.iter().map(|nt| is_negated(nt)).collect();
        let tree = resolve_ops(&neg, &fixities)?;
        self.op_tree(&tree, nts, &terms, &fixities, &op_tys)
    }

    /// Whether `op` is the `$` of the Prelude.
    fn is_apply(&self, op: &CstNode) -> bool {
        op_text(op) == "$"
            && self.lookup_local("$").is_none()
            && self.lookup_value("$").is_ok_and(|v| v.module == "Prelude")
    }

    /// The result of the function type `f` at the argument `arg` of the node `at`. `plain`
    /// gives it for an argument whose type is not quantified.
    fn apply(
        &mut self,
        f: &Ty,
        at: impl FnOnce() -> Key,
        what: &str,
        arg: impl FnOnce(&mut Self) -> R<Ty>,
        plain: impl FnOnce(&mut Self, Ty) -> R<Ty>,
    ) -> R<Ty> {
        self.hint = None;
        let f = self.uses_forall.then(|| self.prune(f));
        let param = f.as_ref().and_then(Ty::as_fun);
        let Some((p, r)) = param.filter(|(p, _)| self.has_forall(p)) else {
            let t = arg(self)?;
            return plain(self, t);
        };
        if let Some(t) = self.checked(at, p, what, arg)? {
            self.unify_at(p, &t, what)?;
        }
        Ok(r.clone())
    }

    /// Infers the expression of the node `at`, whose type should be `want`. Returns its type,
    /// or nothing if `want` is quantified and the expression has that type (ADR 0183).
    fn checked(
        &mut self,
        at: impl FnOnce() -> Key,
        want: &Ty,
        what: &str,
        infer: impl FnOnce(&mut Self) -> R<Ty>,
    ) -> R<Option<Ty>> {
        self.hint = None;
        let Ty::Forall(q) = self.prune(want) else {
            if self.has_forall(want) {
                self.hint = Some(want.clone());
            }
            return infer(self).map(Some);
        };
        let outer = self.level;
        self.level += 1;
        let vars: Vec<Ty> = (0..q.nvars).map(|_| self.fresh_rigid()).collect();
        let (ty, preds) = q.at(&vars);
        let mut names = Vec::new();
        let givens: Vec<Given> = preds
            .into_iter()
            .map(|pred| {
                self.fresh_dict += 1;
                let name = format!("_qdict{}", self.fresh_dict);
                names.push(name.clone());
                Given {
                    pred,
                    dict: Dict::Param(name),
                    last: false,
                }
            })
            .collect();
        if self.has_forall(&ty) {
            self.hint = Some(ty.clone());
        }
        let r = self.with_givens(&givens, |s| {
            let t = infer(s)?;
            s.unify_at(&ty, &t, what)
        });
        self.level = outer;
        r?;
        self.solve(outer, &[], &mut Vec::new(), false)?;
        if !names.is_empty() {
            self.quantified_args.insert(at(), names);
        }
        Ok(None)
    }

    /// Infers the value `at` of the field `f`, whose type is `want`.
    fn field_value(
        &mut self,
        at: impl FnOnce() -> Key,
        want: &Ty,
        f: &str,
        infer: impl FnOnce(&mut Self) -> R<Ty>,
    ) -> R<()> {
        let what = format!("the field '{f}'");
        match self.checked(at, want, &what, infer)? {
            Some(t) => self.unify_at(want, &t, &what),
            None => Ok(()),
        }
    }

    fn op_tree(
        &mut self,
        tree: &OpTree,
        nts: &[&CstNode],
        terms: &[Ty],
        ops: &[OpFixity],
        op_tys: &[Ty],
    ) -> R<Ty> {
        match tree {
            OpTree::Term(i) => Ok(terms[*i].clone()),
            OpTree::Neg(i, inner) => {
                let t = self.op_tree(inner, nts, terms, ops, op_tys)?;
                self.negated(nts[*i], &t);
                Ok(t)
            }
            OpTree::Op(l, i, r) => {
                let l = self.op_tree(l, nts, terms, ops, op_tys)?;
                let r = self.op_tree(r, nts, terms, ops, op_tys)?;
                let res = self.fresh();
                self.unify(&op_tys[*i], &funs(vec![l, r], res.clone()))
                    .map_err(|e| format!("{e} in operator '{}'", ops[*i].name))?;
                Ok(res)
            }
        }
    }

    /// The type and the fixity of an operator between two operands. The fixity is that of
    /// the definition which the operator resolves to (ADR 0197). Errors of its constraints are
    /// reported at `at`.
    fn op_occ(&mut self, op: &CstNode, at: &CstNode) -> R<(Ty, Fixity)> {
        let name = op_text(op);
        let t = self.var_occ_at(op, &name, at)?;
        let (_, name, module, resolved, ..) =
            self.occ_raw.last().ok_or("internal: no occurrence")?;
        let fixity = match resolved {
            Resolved::Local => {
                let number = self.local_numbers.iter().rev().find_map(|m| m.get(name));
                let number = number.ok_or_else(|| format!("internal: '{name}' has no number"))?;
                fixity_of(&self.local_fixities, &FixityKey::Local(*number))
            }
            Resolved::Global(_) => fixity_of(
                &self.prog.fixities,
                &FixityKey::Global(module.clone(), name.clone()),
            ),
        };
        self.op_fixities.insert(key(op), fixity);
        Ok((t, fixity))
    }

    /// Records the type `t` of what the `-` of `nt` negates.
    fn negated(&mut self, nt: &CstNode, t: &Ty) {
        let resolved = self.zonk(t);
        if !matches!(resolved, Ty::Con(ref c) if c == "GHC.Exts.Int#") {
            let id = self.want(nt, Pred::new("Prelude.Num", t.clone()));
            self.lit_raw.push((key(nt), id, false));
        }
    }

    /// Checks the section of `op` and `e`, whose operators already have their fixities.
    fn section(&self, e: &CstNode, op: &CstNode, fixity: Fixity, left: bool) -> R<()> {
        let oe = e.child_rule("OpExpr").ok_or("empty expression")?;
        let neg: Vec<bool> = oe
            .child_rules("NegTerm")
            .into_iter()
            .map(is_negated)
            .collect();
        if !neg.contains(&true) {
            return Ok(());
        }
        let known = |o: &CstNode| {
            let fixity = self.op_fixities.get(&key(o)).copied();
            fixity.ok_or_else(|| format!("internal: '{}' has no fixity", op_text(o)))
        };
        let ops = op_fixities_of(&op_nodes(oe), known)?;
        let op = op_fixities_of(&[op], |_| Ok(fixity))?;
        check_section(&resolve_ops(&neg, &ops)?, &ops, &op[0], left)
    }

    fn app_expr(&mut self, ae: &CstNode) -> R<Ty> {
        let hint = self.hint.take();
        if let Some(c) = ae.child_rule("CaseExpr") {
            return self.case_expr(c);
        }
        if let Some(d) = ae.child_rule("DoExpr") {
            return self.do_expr(d);
        }
        if let Some(l) = ae.child_rule("LetExpr") {
            let blk = l.child_rule("Block").ok_or("bad let")?;
            let body = l.child_rule("Expr").ok_or("bad let")?;
            let decls = blk.child_rules("LetDecl");
            return self.scoped_bindings(&decls, |s| {
                s.hint = hint;
                s.expr(body)
            });
        }
        if let Some(i) = ae.child_rule("IfExpr") {
            return self.if_expr(i);
        }
        if let Some(l) = ae.child_rule("LamExpr") {
            return self.lam_expr(l, hint);
        }
        self.here = place(ae);
        let ses = ae.child_rules("SimpleExpr");
        let mut it = ses.iter();
        let head = it.next().ok_or("empty application")?;
        if ses.len() == 1 {
            self.hint = hint;
        }
        let type_args = ae.child_rules("TypeArg");
        let mut f = if type_args.is_empty() {
            self.simple_expr(head)?
        } else {
            self.type_application(ae, head, &type_args)?
        };
        for a in it {
            let what = format!("the argument '{}'", text(a));
            f = self.apply(
                &f,
                || key(a),
                &what,
                |s| s.simple_expr(a),
                |s, at| {
                    let r = s.fresh();
                    s.unify_at(&f, &fun(at, r.clone()), &what)?;
                    Ok(r)
                },
            )?;
        }
        self.record_type(ae, &f);
        Ok(f)
    }

    /// `head @t1 @t2`, whose type arguments come before the other arguments.
    fn type_application(&mut self, ae: &CstNode, head: &CstNode, type_args: &[&CstNode]) -> R<Ty> {
        let shown = |a: &CstNode| format!("the type argument '{}'", text(a));
        let mut names = ae.children.iter().filter(|c| !c.is_token).skip(1);
        names.find(|c| c.kind == "SimpleExpr");
        if let Some(a) = names.find(|c| c.kind == "TypeArg") {
            return Err(format!("{} must come before the arguments", shown(a)));
        }
        if !takes_type_args(head) {
            return Err(format!(
                "{} needs a name with a type signature before it, but '{}' is none",
                shown(type_args[0]),
                text(head)
            ));
        }
        let mut args = type_args
            .iter()
            .map(|a| self.type_arg(a.child_rule("TypeAtom").ok_or("bad type argument")?))
            .collect::<R<Vec<_>>>()?;
        // Those of `(f @t1) @t2` around this application come later.
        args.append(&mut self.type_args);
        self.type_args = args;
        let t = self.simple_expr(head)?;
        if !self.type_args.is_empty() {
            self.type_args.clear();
            return Err(format!(
                "'{}' has too many type arguments for its type",
                text(ae)
            ));
        }
        Ok(t)
    }

    /// The type that a type argument stands for. Its `_` are new variables.
    fn type_arg(&mut self, at: &CstNode) -> R<TypeArg> {
        if at.child_rule("Underscore").is_some() {
            return Ok(None);
        }
        let counter = std::cell::Cell::new(0u32);
        let mut conv = TyConv {
            inf: self,
            depth: 1,
            marks: 0,
            wild: true,
            vars: self.scoped_tvars.clone(),
            allow_new: false,
            next: Box::new(|| {
                let v = counter.get();
                counter.set(v + 1);
                Ty::Gen(v)
            }),
        };
        let t = conv.type_atom(at)?;
        conv.no_quantified(std::slice::from_ref(&t))?;
        drop(conv);
        let vars: Vec<Ty> = (0..counter.get()).map(|_| self.fresh()).collect();
        Ok(Some(t.map_gen(&|i| vars[i as usize].clone())))
    }

    /// Fails if a type argument follows the name `raw`, whose type has no order of variables.
    fn check_signed(&mut self, raw: &str, signed: impl FnOnce(&Self) -> bool) -> R<()> {
        if self.type_args.is_empty() || signed(self) {
            return Ok(());
        }
        self.type_args.clear();
        Err(format!(
            "'{raw}' takes no type argument, because it has no type signature"
        ))
    }

    fn var_occ(&mut self, node: &CstNode, raw: &str) -> R<Ty> {
        self.var_occ_at(node, raw, node)
    }

    /// The use `node` of a name. Errors of its constraints are reported at `at`.
    fn var_occ_at(&mut self, node: &CstNode, raw: &str, at: &CstNode) -> R<Ty> {
        if split_qual(raw).is_none()
            && let Some(lv) = self.lookup_local(raw).cloned()
        {
            self.check_static(raw)?;
            self.check_signed(raw, |_| lv.signed)?;
            let (t, ids) = self.use_local(at, raw, &lv);
            self.occ_raw.push((
                key(node),
                raw.to_owned(),
                String::new(),
                Resolved::Local,
                ids,
                t.clone(),
            ));
            return Ok(t);
        }
        if is_conname(raw) {
            if let Ok(c) = self.lookup_ctor(raw) {
                let order = if self.type_args.is_empty() {
                    None
                } else {
                    let name = (c.module.clone(), c.name.clone());
                    let orders = [&self.own_ctor_type_args, &self.prog.ctor_type_args];
                    orders.iter().find_map(|o| o.get(&name)).cloned()
                };
                let (t, preds) = self.instantiate_in(&c.scheme, order.as_deref());
                let ids = preds.into_iter().map(|p| self.want(at, p)).collect();
                self.occ_raw.push((
                    key(node),
                    base_of(raw).to_owned(),
                    c.module.clone(),
                    Resolved::Global(ValKind::Ctor),
                    ids,
                    t.clone(),
                ));
                return Ok(t);
            }
            if let Some(ps) = self.lookup_pat_syn(raw) {
                if !ps.bidirectional {
                    return Err(format!(
                        "unidirectional pattern synonym '{raw}' cannot be used in an expression"
                    ));
                }
                self.check_signed(raw, |_| false)?;
                let sym = ps.builder_sym.clone().unwrap_or_default();
                let (t, ids) = self.use_scheme(node, &ps.scheme);
                self.occ_raw.push((
                    key(node),
                    base_of(raw).to_owned(),
                    ps.module.clone(),
                    Resolved::Global(ValKind::Fn {
                        sym,
                        arity: ps.params.len(),
                    }),
                    ids,
                    t.clone(),
                ));
                return Ok(t);
            }
            return Err(self.lookup_ctor(raw).unwrap_err());
        }
        let v = self.lookup_value(raw)?;
        self.check_signed(raw, |s| {
            let name = (v.module.clone(), v.name.clone());
            !s.own_unsigned.contains(&name) && !s.prog.unsigned.contains(&name)
        })?;
        let (t, preds) = match &v.kind {
            ValKind::Method { class } => {
                let (t, preds) = self.instantiate(&v.scheme);
                let ci = self.class_info(class)?;
                let _ = ci;
                (t, preds)
            }
            _ => self.instantiate(&v.scheme),
        };
        self.use_global(&v);
        let ids = preds.into_iter().map(|p| self.want(at, p)).collect();
        self.occ_raw.push((
            key(node),
            v.name.clone(),
            v.module.clone(),
            Resolved::Global(v.kind.clone()),
            ids,
            t.clone(),
        ));
        Ok(t)
    }

    fn simple_expr(&mut self, se: &CstNode) -> R<Ty> {
        let recs = se.child_rules("RecordBraces");
        if !recs.is_empty() || se.child_rule("BracketedExpr").is_none() {
            self.hint = None;
        }
        let t = if !recs.is_empty() {
            self.record_expr(se, &recs)?
        } else {
            self.simple_atom(se)?
        };
        self.record_type(se, &t);
        Ok(t)
    }

    fn simple_atom(&mut self, se: &CstNode) -> R<Ty> {
        if let Some(name) = se.child_rule("ImplicitName") {
            self.require_implicit_params()?;
            let param = implicit_name(name)?;
            let ty = self.fresh();
            let id = self.want(name, Pred::new(&param, ty.clone()));
            self.occ_raw.push((
                key(name),
                param,
                String::new(),
                Resolved::Local,
                vec![id],
                ty.clone(),
            ));
            return Ok(ty);
        }
        if se.child_rule("LazyPat").is_some() {
            return Err(format!(
                "unexpected lazy pattern in expression: '{}'",
                text(se)
            ));
        }
        if se.child_rule("BangPat").is_some() {
            return Err(format!(
                "unexpected bang pattern in expression: '{}'",
                text(se)
            ));
        }
        if let Some(lit) = se.child_rule("Literal") {
            return self.literal(lit);
        }
        if let Some(ue) = se.child_rule("UnboxedExpr") {
            return self.unboxed_expr(ue);
        }
        if let Some(be) = se.child_rule("BracketedExpr") {
            if se.child_rule(crate::sugar::STATIC_BODY).is_none() {
                return self.bracketed(be);
            }
            let scope = std::mem::replace(&mut self.static_scope, self.locals.len());
            let t = self.bracketed(be);
            self.static_scope = scope;
            return t;
        }
        if let Some(le) = se.child_rule("ListExpr") {
            return self.list_expr(se, le);
        }
        if let Some(qn) = se.child_rule("QName") {
            let raw = name_of(qn);
            return self.var_occ(qn, &raw);
        }
        Err(format!(
            "unexpected pattern syntax in an expression: '{}'",
            text(se)
        ))
    }

    fn unboxed_expr(&mut self, ue: &CstNode) -> R<Ty> {
        let t = match parse_unboxed_expr(ue)? {
            UnboxedKind::Tuple(es) => {
                let ts = es
                    .into_iter()
                    .map(|e| self.expr(e))
                    .collect::<R<Vec<_>>>()?;
                utuple(ts)
            }
            UnboxedKind::Sum { total, index, expr } => {
                let t = self.expr(expr)?;
                let ts = (0..total)
                    .map(|i| if i == index { t.clone() } else { self.fresh() })
                    .collect();
                usum(ts)
            }
        };
        self.record_type(ue, &t);
        Ok(t)
    }

    fn unboxed_pat(&mut self, ue: &CstNode) -> R<PatRes> {
        let (t, bs) = match parse_unboxed_expr(ue)? {
            UnboxedKind::Tuple(es) => {
                let mut ts = Vec::new();
                let mut bs = Vec::new();
                for e in es {
                    let (t, b) = self.pat_item(e)?;
                    ts.push(t);
                    bs.extend(b);
                }
                (utuple(ts), bs)
            }
            UnboxedKind::Sum { total, index, expr } => {
                let (t, bs) = self.pat_item(expr)?;
                let ts = (0..total)
                    .map(|i| if i == index { t.clone() } else { self.fresh() })
                    .collect();
                (usum(ts), bs)
            }
        };
        self.record_type(ue, &t);
        Ok((t, bs))
    }

    fn literal(&mut self, lit: &CstNode) -> R<Ty> {
        let t = if let Some(il) = lit.child_rule("IntLit") {
            let raw = text(il);
            if raw.ends_with("##") {
                tcon("GHC.Exts.Word#")
            } else if raw.ends_with('#') {
                tcon("GHC.Exts.Int#")
            } else {
                let v = self.fresh();
                let id = self.want(lit, Pred::new("Prelude.Num", v.clone()));
                self.lit_raw.push((key(lit), id, false));
                v
            }
        } else if let Some(t) = unboxed_lit_type(lit) {
            t
        } else if lit.child_rule("FloatLit").is_some() {
            let v = self.fresh();
            let id = self.want(lit, Pred::new("Prelude.Fractional", v.clone()));
            self.lit_raw.push((key(lit), id, true));
            v
        } else if lit.child_rule("CharLit").is_some() {
            tcon("Prelude.Char")
        } else if let Some(sl) = lit.child_rule("StrLit")
            && text(sl).trim_end().ends_with('#')
        {
            // The tables of the Prelude are bytes without an address (ADR 0181).
            if self.module == "Prelude" {
                tcon("Prelude.Packed")
            } else {
                tcon("GHC.Exts.Addr#")
            }
        } else if self.extensions.is_on("OverloadedStrings") {
            let v = self.fresh();
            let id = self.want(lit, Pred::new("Data.String.IsString", v.clone()));
            self.lit_raw.push((key(lit), id, false));
            v
        } else {
            list(tcon("Prelude.Char"))
        };
        self.record_type(lit, &t);
        Ok(t)
    }

    fn bracketed(&mut self, be: &CstNode) -> R<Ty> {
        let hint = self.hint.take();
        if let Some(ts) = be.child_rule("TupleSection") {
            let slots = ts.child_rules("TupleSlot");
            let mut all_tys = Vec::with_capacity(slots.len());
            let mut arg_tys = Vec::new();
            for sl in slots {
                if let Some(e) = sl.child_rule("Expr") {
                    all_tys.push(self.expr(e)?);
                } else {
                    let v = self.fresh();
                    all_tys.push(v.clone());
                    arg_tys.push(v);
                }
            }
            return Ok(funs(arg_tys, tuple(all_tys)));
        }
        let es = be.child_rules("Expr");
        let op = be
            .children
            .iter()
            .find(|c| (c.is_token && c.text.trim() == "$") || (!c.is_token && c.kind == "InfixOp"));
        if let Some(op) = op {
            let e = es.first().ok_or("bad section")?;
            // `(op e)` is a right section when the operator comes first.
            let op_first = be.children.iter().position(|c| std::ptr::eq(c, op))
                < be.children
                    .iter()
                    .position(|c| !c.is_token && c.kind == "Expr");
            // GHC reports a left section at its start.
            let (ot, fixity) = self.op_occ(op, if op_first { op } else { e })?;
            let et = self.expr(e)?;
            self.section(e, op, fixity, !op_first)?;
            let (a, r) = (self.fresh(), self.fresh());
            return if op_first {
                self.unify_at(
                    &ot,
                    &funs(vec![a.clone(), et], r.clone()),
                    "a right section",
                )?;
                Ok(fun(a, r))
            } else {
                // `(e op)` is `(op) e`, so `op` may take one argument (PostfixOperators).
                self.unify_at(&ot, &fun(et, r.clone()), "a left section")?;
                Ok(r)
            };
        }
        match es.len() {
            0 => Ok(tcon("()")),
            1 => {
                self.hint = hint;
                self.expr(es[0])
            }
            _ => {
                let ts = es.iter().map(|e| self.expr(e)).collect::<R<Vec<_>>>()?;
                Ok(tuple(ts))
            }
        }
    }

    /// The list `le` after the `[` of `se`.
    fn list_expr(&mut self, se: &CstNode, le: &CstNode) -> R<Ty> {
        let es = le.child_rules("Expr");
        let quals = le.child_rules("ListQual");
        let is_range = le
            .children
            .iter()
            .any(|c| c.is_token && c.text.trim() == "..");
        if !quals.is_empty() {
            return self.list_comp(es[0], &quals);
        }
        let elem = self.fresh();
        for e in &es {
            let t = self.expr(e)?;
            self.unify_at(&elem, &t, "a list element")?;
        }
        if is_range {
            let id = self.want(se, Pred::new("Prelude.Enum", elem.clone()));
            self.enum_raw.push((key(le), id));
        }
        Ok(list(elem))
    }

    fn list_comp(&mut self, head: &CstNode, quals: &[&CstNode]) -> R<Ty> {
        let Some((q, rest)) = quals.split_first() else {
            let t = self.expr(head)?;
            return Ok(list(t));
        };
        if let Some(blk) = q.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.local_bindings(&decls, |s| s.list_comp(head, rest));
        }
        let es = q.child_rules("Expr");
        if es.len() == 2 {
            let src = self.expr(es[1])?;
            return self.with_patterns_in(&es[..1], |s| {
                let (pt, binds) = s.patterns(|s| s.pat_expr(es[0]))?;
                s.unify_at(&list(pt), &src, "a list comprehension generator")?;
                s.with_pattern_vars(binds, |s| s.list_comp(head, rest))
            });
        }
        let g = self.expr(es[0])?;
        self.unify_at(&tcon("Prelude.Bool"), &g, "a list comprehension guard")?;
        self.list_comp(head, rest)
    }

    fn check_guards<T>(&mut self, guards: &[&CstNode], k: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let Some((g, rest)) = guards.split_first() else {
            return k(self);
        };
        if let Some(blk) = g.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.local_bindings(&decls, |s| s.check_guards(rest, k));
        }
        let es = g.child_rules("Expr");
        if es.len() == 2 {
            let src = self.expr(es[1])?;
            return self.with_patterns(&es[..1], |s| {
                let (pt, binds) = s.patterns(|s| s.pat_expr(es[0]))?;
                s.unify_at(&pt, &src, "a pattern guard")?;
                s.with_pattern_vars(binds, |s| s.check_guards(rest, k))
            });
        }
        let c = self.expr(es[0])?;
        self.unify_at(&tcon("Prelude.Bool"), &c, "a guard")?;
        self.check_guards(rest, k)
    }

    fn if_expr(&mut self, ie: &CstNode) -> R<Ty> {
        let guards = ie.child_rules("GuardedCaseRhs");
        let res = self.fresh();
        if !guards.is_empty() {
            for g in guards {
                let gs = g
                    .child_rule("GuardList")
                    .map(|gl| gl.child_rules("Guard"))
                    .unwrap_or_default();
                let body = g.child_rule("Expr").ok_or("bad guard")?;
                let res_c = res.clone();
                self.check_guards(&gs, |s| {
                    let b = s.expr(body)?;
                    s.unify_at(&res_c, &b, "a multi-way if")
                })?;
            }
            return Ok(res);
        }
        let es = ie.child_rules("Expr");
        let c = self.expr(es[0])?;
        self.unify_at(&tcon("Prelude.Bool"), &c, "an if condition")?;
        let a = self.expr(es[1])?;
        let b = self.expr(es[2])?;
        self.unify_at(&a, &b, "the branches of an if")?;
        Ok(a)
    }

    /// A lambda. The parameters that are quantified in the type `hint`, which the lambda should
    /// have, get those types (ADR 0183).
    fn lam_expr(&mut self, l: &CstNode, hint: Option<Ty>) -> R<Ty> {
        if let Some(blk) = l.child_rule("Block") {
            let arg = self.fresh();
            let res = self.fresh();
            for alt in blk.child_rules("CaseAlt") {
                self.case_alt(alt, &arg, &res)?;
            }
            return Ok(fun(arg, res));
        }
        if let Some(alts) = cases_alts(l)? {
            return self.cases_expr(l, &alts);
        }
        let pats = l.child_rules("LamPat");
        let body = l.child_rule("Expr").ok_or("bad lambda")?;
        self.with_patterns_in(&pats, |s| {
            let mut binds = Vec::new();
            let mut args = Vec::new();
            let typed = s.patterns(|s| {
                let typed = pats.iter().map(|lp| s.lam_pat(lp));
                typed.collect::<R<Vec<_>>>()
            })?;
            for (t, b) in typed {
                args.push(t);
                binds.extend(b);
            }
            let mut hint = hint.map(|t| s.zonk(&t));
            for t in &args {
                let known = hint.as_ref().and_then(Ty::as_fun);
                let Some((p, r)) = known.map(|(p, r)| (p.clone(), r.clone())) else {
                    hint = None;
                    break;
                };
                if s.has_forall(&p) {
                    s.unify_at(&p, t, "a parameter of a lambda")?;
                }
                hint = Some(r);
            }
            let r = s.with_pattern_vars(binds, |s| {
                s.hint = hint.filter(|t| s.has_forall(t));
                s.expr(body)
            })?;
            Ok(funs(args, r))
        })
    }

    fn cases_expr(&mut self, l: &CstNode, alts: &[CasesAlt<'_>]) -> R<Ty> {
        // Without `LambdaCase`, `\cases x -> e` is a lambda whose first parameter is `cases`.
        let plain = !self.extensions.is_on("LambdaCase")
            && matches!(alts, [a] if a.wc.is_none() && a.rhs.child_rule("Expr").is_some());
        if plain {
            self.cases_lambdas.insert(key(l));
        }
        let args: Vec<Ty> = alts[0].pats.iter().map(|_| self.fresh()).collect();
        let first = plain.then(|| self.fresh());
        let res = self.fresh();
        for a in alts {
            self.with_patterns(&a.pats, |s| {
                let binds = s.patterns(|s| {
                    let mut binds: Vec<(String, Ty)> = first
                        .iter()
                        .map(|t| s.pat_var("cases".to_owned(), t.clone()))
                        .collect();
                    for (p, at) in a.pats.iter().zip(&args) {
                        let (t, b) = s.pat_simple(p)?;
                        s.unify_at(at, &t, "a \\cases pattern")?;
                        binds.extend(b);
                    }
                    Ok(binds)
                })?;
                s.alt_rhs(a.rhs, a.wc, binds, &res)
            })?;
        }
        Ok(funs(first.into_iter().chain(args).collect(), res))
    }

    fn case_expr(&mut self, c: &CstNode) -> R<Ty> {
        let scrut = c.child_rule("Expr").ok_or("bad case")?;
        let st = self.expr(scrut)?;
        let res = self.fresh();
        let blk = c.child_rule("Block").ok_or("bad case")?;
        for alt in blk.child_rules("CaseAlt") {
            self.case_alt(alt, &st, &res)?;
        }
        Ok(res)
    }

    fn case_alt(&mut self, alt: &CstNode, scrut: &Ty, res: &Ty) -> R<()> {
        let at = alt.child_rule("CaseAltAt").ok_or("bad alternative")?;
        let pat = at.child_rule("OpExpr").ok_or("bad alternative")?;
        let rhs = at.child_rule("CaseRhs").ok_or("bad alternative")?;
        self.with_patterns(&[pat], |s| {
            let (pt, binds) = s.patterns(|s| s.pat_op(pat))?;
            s.unify_at(scrut, &pt, "a case pattern")?;
            s.alt_rhs(rhs, at.child_rule("WhereClause"), binds, res)
        })
    }

    /// The right-hand side of an alternative of `case`, `\case` or `\cases`.
    fn alt_rhs(
        &mut self,
        rhs: &CstNode,
        wc: Option<&CstNode>,
        binds: Vec<(String, Ty)>,
        res: &Ty,
    ) -> R<()> {
        let res = res.clone();
        self.with_pattern_vars(binds, |s| {
            s.with_where(wc, |s| {
                if let Some(e) = rhs.child_rule("Expr") {
                    let t = s.expr(e)?;
                    return s.unify_at(&res, &t, "a case alternative");
                }
                for g in guarded_alts(rhs) {
                    let gs = g
                        .child_rule("GuardList")
                        .map(|gl| gl.child_rules("Guard"))
                        .unwrap_or_default();
                    let body = g.child_rule("Expr").ok_or("bad guard")?;
                    let res_c = res.clone();
                    s.check_guards(&gs, |s| {
                        let b = s.expr(body)?;
                        s.unify_at(&res_c, &b, "a case alternative")
                    })?;
                }
                Ok(())
            })
        })
    }

    fn with_where<T>(&mut self, wc: Option<&CstNode>, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        match wc.and_then(|w| w.child_rule("BlockAfter")) {
            Some(ba) => {
                let decls: Vec<&CstNode> = ba.child_rules("TopDecl");
                self.local_bindings(&decls, f)
            }
            None => f(self),
        }
    }

    /// A block with a binding, or an expression before the last one, has the type `m a` of a
    /// monad `m`. A block of only `let` and the last expression has the type of that
    /// expression, which any type can be (ADR 0207).
    fn do_expr(&mut self, d: &CstNode) -> R<Ty> {
        let blk = d.child_rule("Block").ok_or("bad do")?;
        let stmts = blk.child_rules("DoStmt");
        let last = stmts.len().saturating_sub(1);
        let monadic = stmts.iter().enumerate().any(|(i, s)| {
            s.child_rule("PatBindStmt").is_some() || (i < last && s.child_rule("Expr").is_some())
        });
        if !monadic {
            let t = self.let_stmts(&stmts)?;
            self.record_type(d, &t);
            return Ok(t);
        }
        let m = self.fresh();
        let first = stmts
            .iter()
            .find(|s| s.child_rule("Block").is_none())
            .ok_or("bad do")?;
        let id = self.want(first, Pred::new("Prelude.Monad", m.clone()));
        self.do_raw.push((key(d), id));
        let t = self.do_stmts(&stmts, &m)?;
        self.record_type(d, &t);
        Ok(t)
    }

    /// The statements of a `do` without a monad: `let` and the last expression.
    fn require_implicit_params(&self) -> R<()> {
        if self.extensions.is_on("ImplicitParams") {
            Ok(())
        } else {
            Err("implicit parameters require ImplicitParams".into())
        }
    }

    fn scoped_bindings<T>(
        &mut self,
        decls: &[&CstNode],
        body: impl FnOnce(&mut Self) -> R<T>,
    ) -> R<T> {
        if !decls
            .iter()
            .any(|decl| decl.child_rule("ImplicitBind").is_some())
        {
            return self.local_bindings(decls, body);
        }
        self.require_implicit_params()?;
        let givens = decls
            .iter()
            .map(|decl| {
                let bind = decl
                    .child_rule("ImplicitBind")
                    .ok_or("cannot mix implicit parameter and ordinary bindings")?;
                let id = bind
                    .child_rule("ImplicitName")
                    .ok_or("bad implicit binding")?;
                let rhs = bind.child_rule("Expr").ok_or("bad implicit binding")?;
                let ty = self.expr(rhs)?;
                Ok(Given {
                    pred: Pred::new(&implicit_name(id)?, ty),
                    dict: Dict::Param(implicit_binding_symbol(bind)),
                    last: false,
                })
            })
            .collect::<R<Vec<_>>>()?;
        self.with_givens(&givens, body)
    }

    fn let_stmts(&mut self, stmts: &[&CstNode]) -> R<Ty> {
        let (s, rest) = stmts.split_first().ok_or("empty do block")?;
        if let Some(e) = s.child_rule("Expr") {
            return self.expr(e);
        }
        let blk = s.child_rule("Block").ok_or("bad statement")?;
        if rest.is_empty() {
            return Err("the last statement of a do block must be an expression".to_owned());
        }
        let decls = blk.child_rules("LetDecl");
        self.scoped_bindings(&decls, |st| st.let_stmts(rest))
    }

    fn do_stmts(&mut self, stmts: &[&CstNode], m: &Ty) -> R<Ty> {
        let Some((s, rest)) = stmts.split_first() else {
            return Err("empty do block".to_owned());
        };
        if let Some(blk) = s.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            if rest.is_empty() {
                return Err("the last statement of a do block must be an expression".to_owned());
            }
            let m = m.clone();
            return self.scoped_bindings(&decls, |st| st.do_stmts(rest, &m));
        }
        if let Some(pb) = s.child_rule("PatBindStmt") {
            let es = pb.child_rules("Expr");
            let rhs = self.expr(es[1])?;
            let a = self.fresh();
            self.unify_at(&tapp(m.clone(), a.clone()), &rhs, "a do binding")?;
            return self.with_patterns_in(&es[..1], |st| {
                let failable = st.failable_patterns;
                let (pt, binds) = st.patterns(|s| s.pat_expr(es[0]))?;
                st.unify_at(&a, &pt, "a do pattern")?;
                if st.failable_patterns > failable {
                    let id = st.want(s, Pred::new("Prelude.MonadFail", m.clone()));
                    st.do_fail_raw.push((key(s), id));
                }
                if rest.is_empty() {
                    return Err("the last statement of a do block must be an expression".to_owned());
                }
                st.with_pattern_vars(binds, |st| st.do_stmts(rest, m))
            });
        }
        let e = s.child_rule("Expr").ok_or("bad statement")?;
        let t = self.expr(e)?;
        let a = self.fresh();
        self.unify_at(&tapp(m.clone(), a), &t, "a do statement")?;
        if rest.is_empty() {
            return Ok(t);
        }
        self.do_stmts(rest, m)
    }

    /// The record pattern synonym in scope that has all the fields `names`. A constructor
    /// with the fields comes first.
    fn synonym_with_fields(&self, names: &[String]) -> Option<PatSynInfo> {
        let has_all = |fields: &[String]| names.iter().all(|n| fields.contains(n));
        if self
            .scope
            .ctors
            .values()
            .flatten()
            .any(|c| has_all(&c.fields))
        {
            return None;
        }
        self.scope
            .pat_syns
            .values()
            .flatten()
            .find(|p| p.is_record && has_all(&p.params))
            .cloned()
    }

    /// `e {f = v}` with a field of a pattern synonym: takes `e` apart with the synonym and
    /// builds it again, so the type may change (ADR 0183).
    fn synonym_update(
        &mut self,
        rb: &CstNode,
        ps: &PatSynInfo,
        fbs: &[&CstNode],
        names: &[String],
        base: &Ty,
    ) -> R<Ty> {
        if !ps.bidirectional {
            return Err(format!(
                "unidirectional pattern synonym '{}' cannot be used in a record update",
                ps.name
            ));
        }
        let arity = ps.params.len();
        let (old, old_ids) = self.use_scheme(rb, &ps.scheme);
        let (old_args, old_res) = split_fun(&old, arity);
        self.unify_at(&old_res, base, "a record update")?;
        let (new, new_ids) = self.use_scheme(rb, &ps.scheme);
        let (new_args, new_res) = split_fun(&new, arity);
        for ((f, old), new) in ps.params.iter().zip(&old_args).zip(&new_args) {
            let what = format!("the field '{f}'");
            let Some(i) = names.iter().position(|n| n == f) else {
                self.unify_at(new, old, &what)?;
                continue;
            };
            let et = if let Some(e) = fbs[i].child_rule("Expr") {
                self.expr(e)?
            } else {
                self.var_occ(fbs[i], f)?
            };
            self.unify_at(new, &et, &what)?;
        }
        self.synonym_updates_raw
            .push((key(rb), ps.clone(), old_ids, new_ids));
        Ok(new_res)
    }

    /// The constructors of one type that have all the fields `names` of an update. The fields are
    /// in scope, but the constructors need not be.
    fn ctors_with_fields(&self, fbs: &[&CstNode], names: &[String]) -> R<Vec<Arc<CtorInfo>>> {
        let has_all = |c: &&Arc<CtorInfo>| names.iter().all(|n| c.fields.contains(n));
        let in_scope = || self.scope.ctors.values().flatten();
        let field = fbs[0].child_rule("QVarId").map(text).unwrap_or_default();
        let module = self.lookup_value(&field).ok().map(|v| v.module.clone());
        let first = in_scope()
            .chain(self.prog.ctors.values())
            .filter(has_all)
            .find(|c| module.as_ref() == Some(&c.module))
            // A field whose type hides a type variable is not a value.
            .or_else(|| in_scope().find(has_all))
            .ok_or_else(|| format!("no constructor has the field '{}'", names[0]))?;
        let ctors = first.siblings.iter().filter_map(|name| {
            let id = (first.module.clone(), name.clone());
            let is_it = |c: &&Arc<CtorInfo>| (&c.module, &c.name) == (&id.0, &id.1);
            self.prog.ctors.get(&id).or_else(|| in_scope().find(is_it))
        });
        Ok(ctors.filter(has_all).cloned().collect())
    }

    /// `e {f = v}` with a field of a constructor. Its type is that of the `case` expression which
    /// builds each constructor with the fields again, so type arguments may change (ADR 0275).
    fn ctor_update(
        &mut self,
        rb: &CstNode,
        fbs: &[&CstNode],
        names: &[String],
        base: &Ty,
    ) -> R<Ty> {
        let accepted = self.ctors_with_fields(fbs, names)?;
        let result = self.fresh();
        let mut values: Vec<Ty> = Vec::new();
        let mut updates = Vec::new();
        for c in &accepted {
            let outer = self.level;
            self.level += u32::from(c.is_existential());
            let (old, old_dicts, givens) = self.open_scheme(c);
            let (old_args, old_result) = split_fun(&old, c.arity);
            self.unify_at(&old_result, base, "a record update")?;
            let (new, wanted) = self.instantiate(&c.scheme);
            let (new_args, new_result) = split_fun(&new, c.arity);
            self.unify_at(&new_result, &result, "a record update")?;
            for ((f, old), new) in c.fields.iter().zip(&old_args).zip(&new_args) {
                if !names.contains(f) {
                    self.unify_at(new, old, &format!("the field '{f}'"))?;
                }
            }
            let new_dicts = self.with_givens(&givens, |s| {
                Ok(wanted.into_iter().map(|p| s.want(rb, p)).collect())
            })?;
            self.level = outer;
            let at = |n: &String| c.fields.iter().position(|f| f == n);
            let types: Vec<Ty> = (names.iter().filter_map(at))
                .map(|i| new_args[i].clone())
                .collect();
            for ((n, t), value) in names.iter().zip(&types).zip(&values) {
                self.unify_at(t, value, &format!("the field '{n}'"))?;
            }
            values = types;
            updates.push((c.clone(), old_dicts, new_dicts));
        }
        for ((fb, n), t) in fbs.iter().zip(names).zip(&values) {
            match fb.child_rule("Expr") {
                Some(e) => self.field_value(|| key(e), t, n, |s| s.expr(e))?,
                None => self.field_value(|| key(fb), t, n, |s| s.var_occ(fb, n))?,
            }
        }
        self.record_updates_raw.push((key(rb), updates));
        Ok(result)
    }

    fn record_expr(&mut self, se: &CstNode, recs: &[&CstNode]) -> R<Ty> {
        let head = se.child_rule("QName").map(name_of);
        let (mut t, updates) = match head {
            Some(c) if is_conname(&c) => {
                let qn = se.child_rule("QName").unwrap();
                let (ct, fields, arity, res_module, resolved, err_label) = if let Ok(ci) =
                    self.lookup_ctor(&c)
                {
                    (
                        ci.scheme.clone(),
                        ci.fields.clone(),
                        ci.arity,
                        ci.module.clone(),
                        Resolved::Global(ValKind::Ctor),
                        format!("constructor '{c}'"),
                    )
                } else if let Some(ps) = self.lookup_pat_syn(&c) {
                    if !ps.bidirectional {
                        return Err(format!(
                            "unidirectional pattern synonym '{c}' cannot be used in an expression"
                        ));
                    }
                    if !ps.is_record {
                        return Err(format!(
                            "pattern synonym '{c}' is not a record pattern synonym"
                        ));
                    }
                    let sym = ps.builder_sym.clone().unwrap_or_default();
                    let arity = ps.params.len();
                    (
                        ps.scheme,
                        ps.params,
                        arity,
                        ps.module,
                        Resolved::Global(ValKind::Fn { sym, arity }),
                        format!("pattern synonym '{c}'"),
                    )
                } else {
                    return Err(self.lookup_ctor(&c).unwrap_err());
                };
                let (ct, ids) = self.use_scheme(qn, &ct);
                self.occ_raw.push((
                    key(qn),
                    base_of(&c).to_owned(),
                    res_module,
                    resolved,
                    ids,
                    tcon("()"),
                ));
                let (args, res) = split_fun(&ct, arity);
                let mut seen = BTreeSet::new();
                let mut has_dots = false;
                for fb in recs[0].child_rules("FieldBind") {
                    if fb.has_token("..") {
                        has_dots = true;
                        continue;
                    }
                    let f = field_name(fb);
                    seen.insert(f.clone());
                    let idx = fields
                        .iter()
                        .position(|x| *x == f)
                        .ok_or_else(|| format!("{err_label} has no field '{f}'"))?;
                    match fb.child_rule("Expr") {
                        Some(e) => self.field_value(|| key(e), &args[idx], &f, |s| s.expr(e))?,
                        None => {
                            self.field_value(|| key(fb), &args[idx], &f, |s| s.var_occ(fb, &f))?;
                        }
                    }
                }
                if has_dots {
                    let mut wild_occs = Vec::new();
                    for (idx, f) in fields.iter().enumerate() {
                        if seen.contains(f) {
                            continue;
                        }
                        let at = || wild_field_key(recs[0], f);
                        self.field_value(at, &args[idx], f, |s| {
                            let (t, raw_occ) = s.resolve_implicit_var(recs[0], f)?;
                            wild_occs.push(raw_occ);
                            Ok(t)
                        })?;
                    }
                    self.wild_records_raw.push((key(recs[0]), wild_occs));
                }
                (res, &recs[1..])
            }
            _ => (self.simple_atom(se)?, recs),
        };
        for rb in updates {
            let fbs = rb.child_rules("FieldBind");
            if fbs.iter().any(|fb| fb.has_token("..")) {
                return Err("record wildcard '..' is not allowed in record update".to_owned());
            }
            let names: Vec<String> = fbs.iter().map(|fb| field_name(fb)).collect();
            if names.is_empty() {
                return Err("empty record update".to_owned());
            }
            if let Some(ps) = self.synonym_with_fields(&names) {
                t = self.synonym_update(rb, &ps, &fbs, &names, &t)?;
                continue;
            }
            t = self.ctor_update(rb, &fbs, &names, &t)?;
        }
        Ok(t)
    }

    fn resolve_implicit_var(&mut self, node: &CstNode, name: &str) -> R<(Ty, FieldOccRaw)> {
        if let Some(lv) = self.lookup_local(name).cloned() {
            self.check_static(name)?;
            let (t, ids) = self.use_local(node, name, &lv);
            return Ok((
                t.clone(),
                (
                    name.to_owned(),
                    name.to_owned(),
                    String::new(),
                    Resolved::Local,
                    ids,
                    t,
                ),
            ));
        }
        let v = self.lookup_value(name)?;
        self.use_global(&v);
        let (t, preds) = self.instantiate(&v.scheme);
        let ids: Vec<usize> = preds.into_iter().map(|p| self.want(node, p)).collect();
        Ok((
            t.clone(),
            (
                name.to_owned(),
                v.name.clone(),
                v.module.clone(),
                Resolved::Global(v.kind.clone()),
                ids,
                t,
            ),
        ))
    }
}

pub(crate) fn field_name(fb: &CstNode) -> String {
    let raw = fb.child_rule("QVarId").map(text).unwrap_or_default();
    base_of(&raw).to_owned()
}

pub(crate) fn split_fun(t: &Ty, n: usize) -> (Vec<Ty>, Ty) {
    let mut args = Vec::new();
    let mut cur = t.clone();
    for _ in 0..n {
        match cur.as_fun() {
            Some((a, r)) => {
                args.push(a.clone());
                cur = r.clone();
            }
            None => break,
        }
    }
    (args, cur)
}

/// The scope of the variables of one set of patterns, whose names must differ (ADR 0272).
fn mono_binds(binds: Vec<(String, Ty)>) -> R<BTreeMap<String, LocalVar>> {
    check_pattern_vars(binds.iter().map(|(n, _)| n))?;
    Ok(binds
        .into_iter()
        .map(|(n, t)| {
            (
                n,
                LocalVar {
                    scheme: Scheme::mono(t),
                    signed: true,
                    group: None,
                    closed: false,
                },
            )
        })
        .collect())
}

// ---------------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------------

/// `(,)` and `(,,)` as the head of a pattern: how many components the tuple has.
pub(crate) fn tuple_con(se: &CstNode) -> Option<usize> {
    let ts = se.child_rule("BracketedExpr")?.child_rule("TupleSection")?;
    ts.find_first("Expr")
        .is_none()
        .then(|| ts.child_rules("Comma").len() + 1)
}

pub(crate) fn check_tuple_args(n: usize, given: usize) -> R<()> {
    if n == given {
        return Ok(());
    }
    Err(format!(
        "constructor '({})' takes {n} arguments, but the pattern gives {given}",
        ",".repeat(n - 1)
    ))
}

/// The name of an unlifted type.
fn unlifted_name(t: &Ty) -> Option<String> {
    if !crate::lower::is_unlifted_ty(t) {
        return None;
    }
    let Ty::Con(c) = t.spine().0 else { return None };
    Some(if c.starts_with("_U") {
        "(# #)".to_owned()
    } else {
        base_of(c).to_owned()
    })
}

type PatRes = (Ty, Vec<(String, Ty)>);

impl Infer<'_> {
    /// Runs `f` on patterns that are matched together from left to right.
    fn patterns<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let outer = self.pat_left.replace(Vec::new());
        let r = f(self);
        self.pat_left = outer;
        r
    }

    fn pat_var(&mut self, name: String, t: Ty) -> (String, Ty) {
        if let Some(left) = &mut self.pat_left {
            left.push((name.clone(), t.clone()));
        }
        (name, t)
    }

    fn as_pat(&mut self, ap: &CstNode) -> R<PatRes> {
        let v = ap.child_rule("VarId").map(text).unwrap_or_default();
        let inner = ap.child_rule("SimpleExpr").ok_or("bad as pattern")?;
        let t = self.fresh();
        let bind = self.pat_var(v, t.clone());
        let (it, mut b) = self.pat_simple(inner)?;
        self.unify_at(&t, &it, "an as pattern")?;
        b.push(bind);
        Ok((t, b))
    }

    fn pat_expr(&mut self, e: &CstNode) -> R<PatRes> {
        let oe = e.child_rule("OpExpr").ok_or("bad pattern")?;
        let (t, b) = self.pat_op(oe)?;
        if let Some(te) = e.child_rule("TypeExpr") {
            let (_, ann, vars) = self.convert_with_vars(te)?;
            // The new variables are in scope up to the end of `with_patterns`.
            let new: Vec<_> = vars
                .into_iter()
                .filter(|(v, _)| !self.scoped_tvars.contains_key(v))
                .collect();
            if let Some((v, _)) = new.first()
                && !self.binds_types
            {
                return Err(at_place(
                    place(te),
                    &format!("a pattern binding cannot bring the type variable '{v}' into scope"),
                ));
            }
            self.scoped_tvars.extend(new);
            self.unify_at(&ann, &t, "a pattern type annotation")?;
        }
        Ok((t, b))
    }

    fn pat_op(&mut self, oe: &CstNode) -> R<PatRes> {
        let terms = oe
            .child_rules("NegTerm")
            .into_iter()
            .map(|nt| self.pat_term(nt))
            .collect::<R<Vec<_>>>()?;
        self.pat_ops(terms, &op_nodes(oe), oe)
    }

    fn pat_term(&mut self, nt: &CstNode) -> R<PatRes> {
        let ae = nt.child_rule("AppExpr").ok_or("bad pattern")?;
        let r = self.pat_app(ae)?;
        if is_negated(nt) {
            self.want(nt, Pred::new("Prelude.Num", r.0.clone()));
        }
        Ok(r)
    }

    /// Patterns joined by constructor operators, grouped by their fixities (ADR 0223).
    fn pat_ops(&mut self, terms: Vec<PatRes>, ops: &[&CstNode], whole: &CstNode) -> R<PatRes> {
        if ops.iter().any(|o| !is_conname(&op_text(o))) {
            return Err(format!("unsupported operator pattern '{}'", text(whole)));
        }
        let fixities = op_fixities_of(ops, |o| self.pat_op_fixity(o))?;
        fold_ops(terms, &fixities, &mut |l, i, r| {
            let op = &fixities[i].name;
            if op == ":" {
                self.cons_pat(l, r)
            } else {
                self.ctor_pat(ops[i], op, vec![l, r])
            }
        })
    }

    /// The fixity of the constructor or the pattern synonym that `op` resolves to.
    fn pat_op_fixity(&mut self, op: &CstNode) -> R<Fixity> {
        let raw = op_text(op);
        let (module, name) = if raw == ":" {
            ("Prelude".to_owned(), raw)
        } else {
            match self.lookup_ctor(&raw) {
                Ok(c) => (c.module.clone(), c.name.clone()),
                Err(e) => {
                    let ps = self.lookup_pat_syn(&raw).ok_or(e)?;
                    (ps.module, ps.name)
                }
            }
        };
        let fixity = fixity_of(&self.prog.fixities, &FixityKey::Global(module, name));
        self.op_fixities.insert(key(op), fixity);
        Ok(fixity)
    }

    /// A pattern synonym can always fail, even with a `COMPLETE` pragma, and a constructor can
    /// when its type has another one.
    fn note_ctor_pattern(&mut self, ctor: Option<&Arc<CtorInfo>>) {
        if ctor.is_none_or(|c| c.siblings.len() != 1) {
            self.failable_patterns += 1;
        }
    }

    fn cons_pat(&mut self, head: PatRes, tail: PatRes) -> R<PatRes> {
        self.failable_patterns += 1;
        self.unify_at(&list(head.0), &tail.0, "a cons pattern")?;
        let mut binds = tail.1;
        binds.extend(head.1);
        Ok((tail.0, binds))
    }

    fn lazy_pat(&mut self, lp: &CstNode) -> R<PatRes> {
        let inner = lp.child_rule("SimpleExpr").ok_or("bad lazy pattern")?;
        let opened = self.opened_patterns;
        let failable = self.failable_patterns;
        let (t, binds) = self.pat_simple(inner)?;
        self.failable_patterns = failable;
        self.check_not_opened(opened, "a lazy pattern")?;
        self.lazy_raw.push(t.clone());
        self.lazy_raw.extend(binds.iter().map(|(_, t)| t.clone()));
        Ok((t, binds))
    }

    fn pat_app(&mut self, ae: &CstNode) -> R<PatRes> {
        no_type_args(ae)?;
        let ses = ae.child_rules("SimpleExpr");
        if ses.len() == 1 {
            return self.pat_simple(ses[0]);
        }
        let head = ses.first().ok_or("bad pattern")?;
        if let Some(n) = tuple_con(head) {
            check_tuple_args(n, ses.len() - 1)?;
            let mut ts = Vec::new();
            let mut binds = Vec::new();
            for se in &ses[1..] {
                let (t, b) = self.pat_simple(se)?;
                ts.push(t);
                binds.extend(b);
            }
            return Ok((tuple(ts), binds));
        }
        let c = head
            .child_rule("QName")
            .map(name_of)
            .ok_or_else(|| format!("bad constructor pattern '{}'", text(ae)))?;
        let args = ses[1..]
            .iter()
            .map(|s| self.pat_simple(s))
            .collect::<R<Vec<_>>>()?;
        self.ctor_pat(head.child_rule("QName").unwrap(), &c, args)
    }

    fn ctor_pat(&mut self, node: &CstNode, c: &str, args: Vec<PatRes>) -> R<PatRes> {
        if !is_conname(c) {
            return Err(format!("'{c}' is not a constructor in a pattern"));
        }
        let mut ctor = None;
        let (scheme, arity, res_module, resolved, label) = if let Ok(ci) = self.lookup_ctor(c) {
            ctor = Some(ci.clone());
            (
                ci.scheme.clone(),
                ci.arity,
                ci.module.clone(),
                Resolved::Global(ValKind::Ctor),
                "constructor",
            )
        } else if let Some(ps) = self.lookup_pat_syn(c) {
            let arity = ps.params.len();
            (
                ps.scheme,
                arity,
                ps.module,
                Resolved::Global(ValKind::Fn {
                    sym: ps.match_sym,
                    arity,
                }),
                "pattern synonym",
            )
        } else {
            return Err(self.lookup_ctor(c).unwrap_err());
        };
        if arity != args.len() {
            return Err(format!(
                "{label} '{c}' takes {arity} arguments, but the pattern gives {}",
                args.len()
            ));
        }
        let (ct, ids) = match &ctor {
            Some(ci) => (self.open_ctor(node, ci), Vec::new()),
            None => self.use_scheme(node, &scheme),
        };
        self.occ_raw.push((
            key(node),
            base_of(c).to_owned(),
            res_module,
            resolved,
            ids,
            tcon("()"),
        ));
        self.note_ctor_pattern(ctor.as_ref());
        let (fts, res) = split_fun(&ct, arity);
        let mut binds = Vec::new();
        for (ft, (at, b)) in fts.iter().zip(args) {
            self.unify_at(ft, &at, &format!("a pattern of '{c}'"))?;
            binds.extend(b);
        }
        Ok((res, binds))
    }

    /// Runs `f` outside the innermost group of bindings.
    fn outside_group<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        if self.locals.is_empty() {
            let outer = std::mem::replace(&mut self.hides_top_bindings, true);
            let r = f(self);
            self.hides_top_bindings = outer;
            return r;
        }
        let group = self.locals.pop();
        let numbers = self.local_numbers.pop();
        let r = f(self);
        self.locals.extend(group);
        self.local_numbers.extend(numbers);
        r
    }

    fn pat_view(&mut self, vp: &CstNode) -> R<PatRes> {
        let (view, pat) = view_parts(vp)?;
        let failable = self.failable_patterns;
        let left = self.pat_left.take();
        let is_binding = std::mem::take(&mut self.is_binding_pattern);
        let infer_view = |s: &mut Self| match &left {
            Some(vars) => {
                let givens = s.pattern_givens.clone();
                let binds = mono_binds(vars.clone())?;
                s.with_givens(&givens, |s| s.with_scope(binds, |s| s.expr(view)))
            }
            None => s.expr(view),
        };
        let f_ty = if is_binding {
            self.outside_group(infer_view)
        } else {
            infer_view(self)
        }?;
        self.is_binding_pattern = is_binding;
        self.pat_left = left;
        self.failable_patterns = failable;
        let scrut_ty = self.fresh();
        let res_ty = self.fresh();
        self.unify_at(
            &f_ty,
            &fun(scrut_ty.clone(), res_ty.clone()),
            "a view pattern function",
        )?;
        let (pat_ty, binds) = self.pat_item(pat)?;
        self.unify_at(&res_ty, &pat_ty, "a view pattern result")?;
        Ok((scrut_ty, binds))
    }

    /// A part of a pattern that can be a view pattern without parentheses.
    fn pat_item(&mut self, n: &CstNode) -> R<PatRes> {
        if n.kind == "ViewPat" {
            self.pat_view(n)
        } else {
            self.pat_expr(n)
        }
    }

    fn pat_bracketed(&mut self, be: &CstNode) -> R<PatRes> {
        if be.child_rule("TupleSection").is_some() {
            return Err("tuple section is not allowed in a pattern".to_owned());
        }
        match pat_items(be).as_slice() {
            [] => Ok((tcon("()"), Vec::new())),
            [one] => self.pat_item(one),
            many => {
                let mut ts = Vec::new();
                let mut bs = Vec::new();
                for item in many {
                    let (t, b) = self.pat_item(item)?;
                    ts.push(t);
                    bs.extend(b);
                }
                Ok((tuple(ts), bs))
            }
        }
    }

    fn pat_simple(&mut self, se: &CstNode) -> R<PatRes> {
        if let Some(p) = se.child_rule("LazyPat") {
            return self.lazy_pat(p);
        }
        if let Some(bp) = se.child_rule("BangPat") {
            let inner = bp.child_rule("SimpleExpr").ok_or("bad bang pattern")?;
            return self.pat_simple(inner);
        }
        if let Some(ap) = se.child_rule("AsPat") {
            return self.as_pat(ap);
        }
        if let Some(rb) = se.child_rule("RecordBraces") {
            let qn = se.child_rule("QName").ok_or("bad record pattern")?;
            let c = name_of(qn);
            let mut ctor = None;
            let (scheme, fields, arity, res_module, resolved, label) =
                if let Ok(ci) = self.lookup_ctor(&c) {
                    ctor = Some(ci.clone());
                    (
                        ci.scheme.clone(),
                        ci.fields.clone(),
                        ci.arity,
                        ci.module.clone(),
                        Resolved::Global(ValKind::Ctor),
                        "constructor",
                    )
                } else if let Some(ps) = self.lookup_pat_syn(&c) {
                    if !ps.is_record {
                        return Err(format!(
                            "pattern synonym '{c}' is not a record pattern synonym"
                        ));
                    }
                    let arity = ps.params.len();
                    (
                        ps.scheme,
                        ps.params,
                        arity,
                        ps.module,
                        Resolved::Global(ValKind::Fn {
                            sym: ps.match_sym,
                            arity,
                        }),
                        "pattern synonym",
                    )
                } else {
                    return Err(self.lookup_ctor(&c).unwrap_err());
                };
            let (ct, ids) = match &ctor {
                Some(ci) => (self.open_ctor(qn, ci), Vec::new()),
                None => self.use_scheme(qn, &scheme),
            };
            self.note_ctor_pattern(ctor.as_ref());
            let (fts, res) = split_fun(&ct, arity);
            let mut binds = Vec::new();
            let mut seen = BTreeSet::new();
            let mut has_dots = false;
            for fb in rb.child_rules("FieldBind") {
                if fb.has_token("..") {
                    has_dots = true;
                    continue;
                }
                let f = field_name(fb);
                seen.insert(f.clone());
                let idx = fields
                    .iter()
                    .position(|x| *x == f)
                    .ok_or_else(|| format!("{label} '{c}' has no field '{f}'"))?;
                let (pt, b) = if let [e] = pat_items(fb)[..] {
                    self.pat_item(e)?
                } else {
                    let t = self.fresh();
                    (t.clone(), vec![self.pat_var(f.clone(), t)])
                };
                self.unify_at(&fts[idx], &pt, &format!("the field pattern '{f}'"))?;
                binds.extend(b);
            }
            if has_dots {
                for (idx, f) in fields.iter().enumerate() {
                    if !seen.contains(f) {
                        binds.push(self.pat_var(f.clone(), fts[idx].clone()));
                    }
                }
            }
            self.occ_raw.push((
                key(qn),
                base_of(&c).to_owned(),
                res_module,
                resolved,
                ids,
                tcon("()"),
            ));
            return Ok((res, binds));
        }
        if se.child_rule("Underscore").is_some() {
            return Ok((self.fresh(), Vec::new()));
        }
        if let Some(lit) = se.child_rule("Literal") {
            return self.lit_pat(lit);
        }
        if let Some(ue) = se.child_rule("UnboxedExpr") {
            return self.unboxed_pat(ue);
        }
        if let Some(be) = se.child_rule("BracketedExpr") {
            return self.pat_bracketed(be);
        }
        if let Some(le) = se.child_rule("ListExpr") {
            self.failable_patterns += 1;
            let elem = self.fresh();
            let mut bs = Vec::new();
            for e in pat_items(le) {
                let (t, b) = self.pat_item(e)?;
                self.unify_at(&elem, &t, "a list pattern")?;
                bs.extend(b);
            }
            return Ok((list(elem), bs));
        }
        if let Some(qn) = se.child_rule("QName") {
            let n = name_of(qn);
            if is_conname(&n) {
                return self.ctor_pat(qn, &n, Vec::new());
            }
            let t = self.fresh();
            return Ok((t.clone(), vec![self.pat_var(n, t)]));
        }
        Err(format!("unsupported pattern '{}'", text(se)))
    }

    fn lit_pat(&mut self, lit: &CstNode) -> R<PatRes> {
        self.failable_patterns += 1;
        if let Some(il) = lit.child_rule("IntLit") {
            let raw = text(il);
            if raw.ends_with("##") {
                return Ok((tcon("GHC.Exts.Word#"), Vec::new()));
            }
            if raw.ends_with('#') {
                return Ok((tcon("GHC.Exts.Int#"), Vec::new()));
            }
        }
        if let Some(t) = unboxed_lit_type(lit) {
            if lit.child_rule("FloatLit").is_some() {
                return Err(format!(
                    "the unboxed literal '{}' cannot be a pattern",
                    text(lit)
                ));
            }
            return Ok((t, Vec::new()));
        }
        let numeric = if lit.child_rule("IntLit").is_some() {
            Some("Prelude.Num")
        } else if lit.child_rule("FloatLit").is_some() {
            Some("Prelude.Fractional")
        } else {
            None
        };
        let t = if let Some(class) = numeric {
            let v = self.fresh();
            let num = self.want(lit, Pred::new(class, v.clone()));
            let eq = self.want(lit, Pred::new("Prelude.Eq", v.clone()));
            self.litpat_raw.push((key(lit), num, eq));
            v
        } else if lit.child_rule("CharLit").is_some() {
            tcon("Prelude.Char")
        } else if lit.child_rule("StrLit").is_some() && self.extensions.is_on("OverloadedStrings") {
            let v = self.fresh();
            let is_string = self.want(lit, Pred::new("Data.String.IsString", v.clone()));
            let eq = self.want(lit, Pred::new("Prelude.Eq", v.clone()));
            self.strlitpat_raw.push((key(lit), is_string, eq));
            v
        } else {
            list(tcon("Prelude.Char"))
        };
        Ok((t, Vec::new()))
    }

    fn lam_pat(&mut self, lp: &CstNode) -> R<PatRes> {
        if let Some(p) = lp.child_rule("LazyPat") {
            return self.lazy_pat(p);
        }
        if let Some(bp) = lp.child_rule("BangPat") {
            let inner = bp.child_rule("SimpleExpr").ok_or("bad bang pattern")?;
            return self.pat_simple(inner);
        }
        if let Some(ap) = lp.child_rule("AsPat") {
            return self.as_pat(ap);
        }
        if lp.child_rule("RecordBraces").is_some() {
            return self.pat_simple(lp);
        }
        if lp.child_rule("Underscore").is_some() {
            return Ok((self.fresh(), Vec::new()));
        }
        if let Some(lit) = lp.child_rule("Literal") {
            return self.lit_pat(lit);
        }
        if let Some(ue) = lp.child_rule("UnboxedExpr") {
            return self.unboxed_pat(ue);
        }
        if let Some(be) = lp.child_rule("BracketedExpr") {
            return self.pat_bracketed(be);
        }
        if let Some(le) = lp.child_rule("ListExpr") {
            let elem = self.fresh();
            let mut bs = Vec::new();
            for e in pat_items(le) {
                let (t, b) = self.pat_item(e)?;
                self.unify_at(&elem, &t, "a list pattern")?;
                bs.extend(b);
            }
            return Ok((list(elem), bs));
        }
        if let Some(qn) = lp.child_rule("QName") {
            let n = name_of(qn);
            if is_conname(&n) {
                return self.ctor_pat(qn, &n, Vec::new());
            }
            let t = self.fresh();
            return Ok((t.clone(), vec![self.pat_var(n, t)]));
        }
        Err(format!("unsupported pattern '{}'", text(lp)))
    }

    /// Patterns of a function clause's left-hand side.
    fn lhs_pats(&mut self, lhs: &CstNode) -> R<Vec<PatRes>> {
        let aes = lhs.child_rules("AppExpr");
        let ops = lhs.child_rules("InfixOp");
        if !ops.is_empty() && aes.len() >= 2 {
            return Ok(vec![self.pat_app(aes[0])?, self.pat_app(aes[1])?]);
        }
        let ses = aes[0].child_rules("SimpleExpr");
        ses[1..].iter().map(|s| self.pat_simple(s)).collect()
    }

    /// The pattern of a pattern binding's left-hand side.
    fn lhs_pattern(&mut self, lhs: &CstNode) -> R<PatRes> {
        let terms = lhs
            .child_rules("AppExpr")
            .into_iter()
            .map(|ae| self.pat_app(ae))
            .collect::<R<Vec<_>>>()?;
        self.pat_ops(terms, &lhs.child_rules("InfixOp"), lhs)
    }
}

// ---------------------------------------------------------------------------
// Bindings
// ---------------------------------------------------------------------------

/// A group of declarations: function bindings (clauses with the same name), pattern
/// bindings, and signatures.
pub(crate) struct Group<'a> {
    pub(crate) funs: Vec<(String, Vec<&'a CstNode>)>,
    pub(crate) pats: Vec<&'a CstNode>,
    pub(crate) sigs: BTreeMap<String, &'a CstNode>,
}

pub(crate) fn group_decls<'a>(decls: &[&'a CstNode]) -> Group<'a> {
    let mut g = Group {
        funs: Vec::new(),
        pats: Vec::new(),
        sigs: BTreeMap::new(),
    };
    for d in decls {
        if let Some(ts) = d.child_rule("TypeSig") {
            let te = ts.child_rule("TypeExpr");
            for vn in ts.child_rules("VarName") {
                if let Some(te) = te {
                    g.sigs.insert(name_of(vn), te);
                }
            }
        } else if let Some(fb) = d.child_rule("FunBind") {
            match funbind_head(fb) {
                Some((name, _)) => match g.funs.last_mut() {
                    Some((n, cl)) if *n == name => cl.push(fb),
                    _ => g.funs.push((name, vec![fb])),
                },
                None => g.pats.push(fb),
            }
        }
    }
    g
}

/// A binding without a signature of its own.
enum Binding<'a> {
    Fun(&'a str, &'a [&'a CstNode]),
    /// A pattern binding and its variables.
    Pat(&'a CstNode, BTreeSet<String>),
}

impl Binding<'_> {
    fn names(&self) -> Vec<String> {
        match self {
            Binding::Fun(n, _) => vec![(*n).to_owned()],
            Binding::Pat(_, ns) => ns.iter().cloned().collect(),
        }
    }

    fn clauses(&self) -> Vec<&CstNode> {
        match self {
            Binding::Fun(_, cls) => cls.to_vec(),
            Binding::Pat(pb, _) => vec![pb],
        }
    }
}

fn has_gen(t: &Ty, i: u32) -> bool {
    match t {
        Ty::Gen(j) => *j == i,
        Ty::App(a, b) => has_gen(a, i) || has_gen(b, i),
        Ty::Forall(q) => q.types().any(|t| has_gen(t, i)),
        _ => false,
    }
}

/// The type variables of the signature `sig` in the order of type arguments: that of its
/// `forall`, or else of the first uses.
fn written_type_vars(sig: &CstNode) -> Vec<String> {
    fn go(n: &CstNode, out: &mut Vec<String>) {
        if n.kind == "KindSig" {
            return;
        }
        if n.kind == "TypeAtom"
            && let Some(v) = n.child_rule("VarId").map(text)
            && !out.contains(&v)
        {
            out.push(v);
        }
        n.children.iter().for_each(|c| go(c, out));
    }
    if let Some(fa) = sig.child_rule("Forall") {
        return forall_vars(fa);
    }
    let mut out = Vec::new();
    go(sig, &mut out);
    out
}

fn forall_vars(fa: &CstNode) -> Vec<String> {
    let params = fa.child_rules("TyParam");
    let names = params.iter().filter_map(|p| p.child_rule("VarId"));
    names.map(text).collect()
}

/// Fails if the `forall` of an instance names a variable twice, or leaves out a variable of the
/// context or of the head.
fn check_instance_forall(ib: &CstNode) -> R<()> {
    fn free(n: &CstNode, bound: &[String]) -> Option<String> {
        if n.kind == "TypeAtom"
            && let Some(v) = n.child_rule("VarId").map(text)
            && !bound.contains(&v)
        {
            return Some(v);
        }
        n.children.iter().find_map(|c| free(c, bound))
    }
    let Some(bound) = ib.child_rule("Forall").map(forall_vars) else {
        return Ok(());
    };
    for (i, v) in bound.iter().enumerate() {
        if bound[..i].contains(v) {
            return Err(format!(
                "conflicting definitions for the type variable '{v}'"
            ));
        }
    }
    let head = ib.children.iter();
    let mut head = head.filter(|c| c.kind == "Context" || c.kind == "TypeAtom");
    match head.find_map(|c| free(c, &bound)) {
        Some(v) => Err(format!("type variable '{v}' is not in scope")),
        None => Ok(()),
    }
}

/// Fails if the pattern or the left-hand side `ae` has a type argument.
fn no_type_args(ae: &CstNode) -> R<()> {
    match ae.child_rule("TypeArg") {
        Some(a) => Err(format!(
            "the type argument '{}' in a pattern is not supported (an as-pattern has no white space before '@')",
            text(a)
        )),
        None => Ok(()),
    }
}

/// Whether `se` is a name that can take type arguments, maybe in parentheses and with other
/// type arguments.
fn takes_type_args(se: &CstNode) -> bool {
    if se.child_rule("RecordBraces").is_some() {
        return false;
    }
    let inner = se.child_rule("BracketedExpr").and_then(|be| {
        let [e] = be.child_rules("Expr")[..] else {
            return None;
        };
        let parts: Vec<&CstNode> = be.children.iter().filter(|c| !c.is_token).collect();
        let oe = e.child_rule("OpExpr")?;
        let [nt] = oe.child_rules("NegTerm")[..] else {
            return None;
        };
        let plain = e.child_rule("TypeExpr").is_none()
            && parts
                .iter()
                .all(|c| matches!(c.kind.as_str(), "Expr" | "RParen"))
            && op_nodes(oe).is_empty()
            && !is_negated(nt);
        nt.child_rule("AppExpr").filter(|_| plain)
    });
    match inner {
        Some(ae) => matches!(ae.child_rules("SimpleExpr")[..], [se] if takes_type_args(se)),
        None => se.child_rule("QName").is_some(),
    }
}

/// Adds the type variables of the type `n` to `vars` as constants of the same names, which
/// an error shows.
fn type_var_names(n: &CstNode, vars: &mut BTreeMap<String, Ty>) {
    if n.kind == "VarId" {
        vars.insert(text(n), Ty::Con(text(n)));
    }
    for c in &n.children {
        type_var_names(c, vars);
    }
}

/// The type variables in the result type `r` of the constructor `ctor`, which stand for the
/// parameters of the data type `name`. The result of a constructor of a data type without
/// GADTs is the type at different variables. `shown` is the result type in an error.
fn gadt_params(name: &str, ctor: &str, arity: usize, r: &CstNode, shown: &Ty) -> R<Vec<String>> {
    let atoms = r
        .child_rule("TypeApp")
        .map(|ta| ta.child_rules("TypeAtom"))
        .unwrap_or_default();
    let (head, args) = atoms.split_first().ok_or("bad constructor")?;
    let head = head.child_rule("QConId").map(text).unwrap_or_default();
    if base_of(&head) != name || args.len() != arity {
        return Err(format!(
            "constructor '{ctor}' returns '{shown}', which is not the type '{name}' with its {arity} parameters"
        ));
    }
    let vars: BTreeSet<String> = args
        .iter()
        .filter_map(|a| a.child_rule("VarId").map(text))
        .collect();
    if vars.len() < arity {
        return Err(format!(
            "constructor {ctor} refines the result type to {shown}, which needs GADTs; GADTs is not supported (ADR 0183)"
        ));
    }
    Ok(args.iter().map(|a| text(a)).collect())
}

/// The constructor of a `newtype` has one field, without a strictness annotation.
fn check_newtype_con(cd: &CstNode, cname: &str, arity: usize) -> R<()> {
    if arity != 1 {
        return Err(at_place(
            place(cd),
            &format!(
                "the constructor '{cname}' of a newtype must have exactly one field, but it has {arity}"
            ),
        ));
    }
    let fields = ["FieldDecl", "ArgType"].map(|kind| cd.child_rules(kind));
    let marked =
        |f: &&&CstNode| f.child_rule("StrictMark").is_some() || f.child_rule("LazyMark").is_some();
    match fields.iter().flatten().find(marked) {
        Some(f) => Err(at_place(
            place(f),
            &format!(
                "the field of the constructor '{cname}' of a newtype cannot have a strictness annotation"
            ),
        )),
        None => Ok(()),
    }
}

/// Whether the pattern of a binding is `!p`.
fn is_strict_binding(pb: &CstNode) -> bool {
    pb.child_rule("FunBindAt")
        .and_then(|fba| fba.child_rule("LhsExpr")?.child_rule("AppExpr"))
        .is_some_and(|ae| match ae.child_rules("SimpleExpr")[..] {
            [se] => se.child_rule("BangPat").is_some(),
            _ => false,
        })
}

/// The fields that record patterns, constructions and updates in `n` name.
fn field_refs_in(n: &CstNode, out: &mut BTreeSet<String>) {
    if !n.is_token && n.kind == "FieldBind" {
        out.insert(field_name(n));
    }
    for c in &n.children {
        field_refs_in(c, out);
    }
}

/// Names a declaration refers to (approximation by name text), for dependency order.
fn refs_in(n: &CstNode, out: &mut BTreeSet<String>) {
    if !n.is_token && (n.kind == "QName" || n.kind == "InfixOp") {
        out.insert(
            op_text(n)
                .trim_matches(|c| c == '(' || c == ')')
                .trim()
                .to_owned(),
        );
    }
    for c in &n.children {
        refs_in(c, out);
    }
}

/// The names that the clause `c` refers to. `views` gets the ones in the view patterns on the left
/// side of a pattern binding, which are outside the group of the binding (ADR 0288).
fn refs_of_clause(c: &CstNode, out: &mut BTreeSet<String>, views: &mut BTreeSet<String>) {
    fn of_pattern(n: &CstNode, out: &mut BTreeSet<String>, views: &mut BTreeSet<String>) {
        if n.kind == "ViewPat"
            && let Ok((view, pat)) = view_parts(n)
        {
            refs_in(view, views);
            of_pattern(pat, out, views);
            return;
        }
        if n.kind == "QName" || n.kind == "InfixOp" {
            refs_in(n, out);
            return;
        }
        for c in &n.children {
            of_pattern(c, out, views);
        }
    }
    let binding = (c.kind == "FunBind" && funbind_head(c).is_none())
        .then(|| c.child_rule("FunBindAt"))
        .flatten();
    let Some(binding) = binding else {
        refs_in(c, out);
        return;
    };
    for part in &binding.children {
        if part.kind == "LhsExpr" {
            of_pattern(part, out, views);
        } else {
            refs_in(part, out);
        }
    }
}

/// The type synonyms of a module, each after the ones that it uses. A synonym is replaced by
/// its right side where it is used, so a cycle has no meaning.
fn synonyms_in_order<'a>(module: &str, decls: &[&'a CstNode]) -> R<Vec<(String, &'a CstNode)>> {
    fn uses(n: &CstNode, out: &mut BTreeSet<String>) {
        if n.kind == "QConId" {
            out.insert(text(n));
        }
        for c in &n.children {
            uses(c, out);
        }
    }
    let mut names = Vec::new();
    let mut decl_of = BTreeMap::new();
    let mut deps = BTreeMap::new();
    for tsd in decls.iter().filter_map(|td| td.child_rule("TypeDecl")) {
        let name = tsd.child_rule("ConId").map(text).ok_or("bad type")?;
        let mut used = BTreeSet::new();
        uses(tsd.child_rule("TypeExpr").ok_or("bad type")?, &mut used);
        // `Main.B` in `Main` is `B`.
        let own: Vec<String> = used
            .iter()
            .filter_map(|u| Some(u.strip_prefix(module)?.strip_prefix('.')?.to_owned()))
            .collect();
        used.extend(own);
        decl_of.insert(name.clone(), tsd);
        names.push(name.clone());
        deps.insert(name, used);
    }
    let mut out = Vec::new();
    for group in sccs(&names, &deps) {
        if group.len() > 1 || deps[&group[0]].contains(&group[0]) {
            let cycle: Vec<&str> = names
                .iter()
                .filter(|n| group.contains(n))
                .map(String::as_str)
                .collect();
            return Err(format!("cycle in type synonyms: {}", cycle.join(", ")));
        }
        out.extend(group.into_iter().map(|n| {
            let tsd = decl_of[&n];
            (n, tsd)
        }));
    }
    Ok(out)
}

/// Strongly connected components in dependency order (Tarjan).
fn sccs(names: &[String], deps: &BTreeMap<String, BTreeSet<String>>) -> Vec<Vec<String>> {
    struct St<'a> {
        idx: BTreeMap<String, usize>,
        low: BTreeMap<String, usize>,
        on: BTreeSet<String>,
        stack: Vec<String>,
        out: Vec<Vec<String>>,
        n: usize,
        deps: &'a BTreeMap<String, BTreeSet<String>>,
    }
    fn visit(s: &mut St, v: &str) {
        s.idx.insert(v.to_owned(), s.n);
        s.low.insert(v.to_owned(), s.n);
        s.n += 1;
        s.stack.push(v.to_owned());
        s.on.insert(v.to_owned());
        let ws: Vec<String> = s
            .deps
            .get(v)
            .map(|d| d.iter().cloned().collect())
            .unwrap_or_default();
        for w in ws {
            if !s.deps.contains_key(&w) {
                continue;
            }
            if !s.idx.contains_key(&w) {
                visit(s, &w);
                let lw = s.low[&w];
                let lv = s.low[v];
                s.low.insert(v.to_owned(), lv.min(lw));
            } else if s.on.contains(&w) {
                let iw = s.idx[&w];
                let lv = s.low[v];
                s.low.insert(v.to_owned(), lv.min(iw));
            }
        }
        if s.low[v] == s.idx[v] {
            let mut comp = Vec::new();
            while let Some(w) = s.stack.pop() {
                s.on.remove(&w);
                let done = w == v;
                comp.push(w);
                if done {
                    break;
                }
            }
            s.out.push(comp);
        }
    }
    let mut st = St {
        idx: BTreeMap::new(),
        low: BTreeMap::new(),
        on: BTreeSet::new(),
        stack: Vec::new(),
        out: Vec::new(),
        n: 0,
        deps,
    };
    for n in names {
        if !st.idx.contains_key(n) {
            visit(&mut st, n);
        }
    }
    st.out
}

/// The equations in the `where` clause of the pattern synonym `name`, which has `params`
/// arguments. They may take another number of arguments, but all the same one (ADR 0202).
fn pat_syn_builder(name: &str, params: usize, block: &CstNode) -> R<PatSynBuilder> {
    let clauses: Vec<CstNode> = block
        .child_rules("TopDecl")
        .into_iter()
        .filter_map(|t| t.child_rule("FunBind").cloned())
        .collect();
    let mut arity = None;
    for fb in &clauses {
        let lhs = fb
            .child_rule("FunBindAt")
            .and_then(|f| f.child_rule("LhsExpr"))
            .ok_or("bad builder binding")?;
        let (head, n) = builder_head(lhs)?;
        if head != name {
            return Err(format!(
                "the builder for pattern synonym '{name}' defines '{head}'"
            ));
        }
        if *arity.get_or_insert(n) != n {
            return Err(format!(
                "the equations of the builder for pattern synonym '{name}' have different numbers of arguments"
            ));
        }
    }
    let arity = arity
        .ok_or_else(|| format!("pattern synonym '{name}' where clause needs a builder equation"))?;
    if arity == params
        && let [fb] = clauses.as_slice()
        && let Some((vars, body)) = simple_equation(fb)
    {
        return Ok(PatSynBuilder::Expr(vars, body));
    }
    Ok(PatSynBuilder::Clauses { arity, clauses })
}

/// The constructor that an equation of a builder defines, and the number of its arguments.
fn builder_head(lhs: &CstNode) -> R<(String, usize)> {
    match lhs.child_rules("InfixOp").as_slice() {
        [] => {
            let app = lhs.child_rule("AppExpr").ok_or("bad builder lhs")?;
            let ses = app.child_rules("SimpleExpr");
            let head = ses.first().ok_or("bad builder lhs")?;
            Ok((name_of(head), ses.len() - 1))
        }
        [op] => Ok((op_text(op), 2)),
        _ => Err("bad builder lhs".to_owned()),
    }
}

/// The arguments and the body of an equation without other patterns than variables, guards and
/// a `where` clause.
fn simple_equation(fb: &CstNode) -> Option<(Vec<String>, CstNode)> {
    let fba = fb.child_rule("FunBindAt")?;
    let lhs = fba.child_rule("LhsExpr")?;
    if fba.child_rule("WhereClause").is_some() || lhs.child_rule("InfixOp").is_some() {
        return None;
    }
    let ses = lhs.child_rule("AppExpr")?.child_rules("SimpleExpr");
    let vars = ses[1..]
        .iter()
        .map(|se| {
            let n = name_of(se.child_rule("QName")?);
            (n == text(se) && !is_conname(&n)).then_some(n)
        })
        .collect::<Option<Vec<_>>>()?;
    Some((vars, fba.child_rule("FunRhs")?.child_rule("Expr")?.clone()))
}

/// Whether a declaration derives the class, whatever its qualifier.
fn derives(decls: &[&CstNode], class: &str) -> bool {
    let clauses = decls
        .iter()
        .filter_map(|td| {
            td.child_rule("DataDecl")
                .or_else(|| td.child_rule("NewtypeDecl"))
        })
        .flat_map(|dd| dd.child_rules("Deriving"))
        .flat_map(|dv| dv.child_rules("QConId"));
    let standalone = standalone_instances(decls).filter_map(|ib| ib.child_rule("QConId"));
    clauses
        .chain(standalone)
        .any(|c| base_of(&text(c)) == class)
}

/// The bodies of the instances from a standalone `deriving` (ADR 0221).
fn standalone_instances<'a>(decls: &[&'a CstNode]) -> impl Iterator<Item = &'a CstNode> {
    decls
        .iter()
        .filter_map(|td| td.child_rule("InstanceDecl")?.child_rule("InstBody"))
        .filter(|ib| ib.child_rule(STANDALONE).is_some())
}

/// The least number of a type parameter in the type.
fn first_gen(t: &Ty) -> u32 {
    match t {
        Ty::Gen(i) => *i,
        Ty::App(f, a) => first_gen(f).min(first_gen(a)),
        Ty::Forall(q) => q.types().map(first_gen).min().unwrap_or(u32::MAX),
        Ty::Con(_) | Ty::Var(_) | Ty::Bound(..) => u32::MAX,
    }
}

impl Infer<'_> {
    /// Infers the clauses of one function binding against `t`.
    fn clauses(&mut self, clauses: &[&CstNode], t: &Ty) -> R<()> {
        for fb in clauses {
            let fba = fb.child_rule("FunBindAt").ok_or("bad binding")?;
            let lhs = fba.child_rule("LhsExpr").ok_or("bad binding")?;
            let rhs = fba.child_rule("FunRhs").ok_or("bad binding")?;
            let wc = fba.child_rule("WhereClause");
            self.with_patterns(&[lhs], |s| {
                let mut binds = Vec::new();
                let mut args = Vec::new();
                for (pt, b) in s.patterns(|s| s.lhs_pats(lhs))? {
                    args.push(pt);
                    binds.extend(b);
                }
                // A pattern that is not a variable takes a quantified argument at one type.
                let mut known = s.uses_forall.then(|| s.prune(t));
                for arg in &mut args {
                    let Some((p, r)) = known
                        .as_ref()
                        .and_then(Ty::as_fun)
                        .map(|(p, r)| (s.prune(p), s.prune(r)))
                    else {
                        break;
                    };
                    if let Ty::Forall(q) = &p
                        && q.preds.is_empty()
                        && !matches!(s.prune(arg), Ty::Var(_))
                    {
                        let vars: Vec<Ty> = (0..q.nvars).map(|_| s.fresh_instance()).collect();
                        let want = q.at(&vars).0;
                        s.unify_at(&want, arg, "a pattern of an argument")?;
                        *arg = p.clone();
                    }
                    known = Some(r);
                }
                let res = s.fresh();
                // `funbind_head` has no name for the equations of a builder.
                let name = match funbind_head(fb) {
                    Some((name, _)) => name,
                    None => builder_head(lhs)?.0,
                };
                s.unify_at(
                    t,
                    &funs(args, res.clone()),
                    &format!("the definition of '{name}'"),
                )?;
                s.with_pattern_vars(binds, |s| s.with_where(wc, |s| s.fun_rhs(rhs, &res, &name)))
            })?;
        }
        Ok(())
    }

    fn fun_rhs(&mut self, rhs: &CstNode, res: &Ty, name: &str) -> R<()> {
        if let Some(e) = rhs.child_rule("Expr") {
            self.hint = self.has_forall(res).then(|| res.clone());
            let t = self.expr(e)?;
            return self.unify_at(res, &t, &format!("the body of '{name}'"));
        }
        for g in rhs.child_rules("GuardedRhs") {
            let gs = g
                .child_rule("GuardList")
                .map(|gl| gl.child_rules("Guard"))
                .unwrap_or_default();
            let body = g.child_rule("Expr").ok_or("bad guard")?;
            self.check_guards(&gs, |s| {
                let b = s.expr(body)?;
                s.unify_at(res, &b, &format!("the body of '{name}'"))
            })?;
        }
        Ok(())
    }

    /// Infers a pattern binding `p = e`; returns the bound names and types.
    fn pat_binding(&mut self, fb: &CstNode) -> R<Vec<(String, Ty)>> {
        let fba = fb.child_rule("FunBindAt").ok_or("bad binding")?;
        let lhs = fba.child_rule("LhsExpr").ok_or("bad binding")?;
        let rhs = fba.child_rule("FunRhs").ok_or("bad binding")?;
        let wc = fba.child_rule("WhereClause");
        let opened = self.opened_patterns;
        let outer = std::mem::replace(&mut self.binds_types, false);
        let outer_binding = std::mem::replace(&mut self.is_binding_pattern, true);
        let pattern = self.patterns(|s| s.lhs_pattern(lhs));
        self.is_binding_pattern = outer_binding;
        self.binds_types = outer;
        let (pt, binds) = pattern?;
        self.check_not_opened(opened, "a pattern binding")?;
        check_pattern_vars(binds.iter().map(|(n, _)| n))?;
        self.pat_bind_raw
            .push((key(fb), binds.iter().map(|(_, t)| t.clone()).collect()));
        self.with_where(wc, |s| s.fun_rhs(rhs, &pt, "a pattern binding"))?;
        Ok(binds)
    }

    /// Converts a signature into a scheme. Its variables are `Gen`.
    fn sig_scheme(&self, te: &CstNode) -> R<Scheme> {
        Ok(self.sig_scheme_with_scoped(te)?.0)
    }

    /// Converts a signature into a scheme, returning any top-level `forall` bindings
    /// `(var_name, gen_index)` for `ScopedTypeVariables`.
    fn sig_scheme_with_scoped(&self, te: &CstNode) -> R<(Scheme, Vec<(String, Ty)>)> {
        let counter = std::cell::Cell::new(0u32);
        let mut vars = self.scoped_tvars.clone();
        let mut scoped = Vec::new();
        if let Some(fa) = te.child_rule("Forall") {
            for p in fa.child_rules("TyParam") {
                if let Some(v) = p.child_rule("VarId").map(text) {
                    let idx = counter.get();
                    counter.set(idx + 1);
                    vars.insert(v.clone(), Ty::Gen(idx));
                    scoped.push((v, Ty::Gen(idx)));
                }
            }
        }
        let mut conv = TyConv {
            inf: self,
            depth: 0,
            marks: 0,
            wild: false,
            vars,
            allow_new: true,
            next: Box::new(|| {
                let v = counter.get();
                counter.set(v + 1);
                Ty::Gen(v)
            }),
        };
        let (preds, ty) = conv.type_expr(te)?;
        let (preds, equalities) = split_equalities(preds);
        self.check_equalities(te, &equalities)?;
        Ok((
            Scheme {
                ngen: counter.get(),
                preds,
                equalities,
                ty,
            },
            scoped,
        ))
    }

    /// Checks a binding against its signature with dictionary parameters `params` for
    /// the signature's context. `scoped` are the type variables that the body can use.
    fn check_sig_scoped(
        &mut self,
        name: &str,
        scheme: &Scheme,
        params: &[String],
        scoped: &[(String, Ty)],
        own: Option<(&Pred, &Dict)>,
        body: &dyn Fn(&mut Self, &Ty) -> R<()>,
    ) -> R<()> {
        let outer = self.level;
        self.level += 1;
        let skolems: Vec<Ty> = (0..scheme.ngen).map(|_| self.fresh_rigid()).collect();
        self.uses_forall |= scheme.ty.has_forall();
        let ty = scheme.ty.map_gen(&|i| skolems[i as usize].clone());
        let saved_scoped: Vec<(String, Option<Ty>)> = scoped
            .iter()
            .map(|(v, t)| {
                let t = t.map_gen(&|i| skolems[i as usize].clone());
                (v.clone(), self.scoped_tvars.insert(v.clone(), t))
            })
            .collect();
        let at_skolems = |p: &Pred| p.map(|t| t.map_gen(&|i| skolems[i as usize].clone()));
        let givens: Vec<Given> = own
            .into_iter()
            .map(|(p, d)| Given {
                pred: at_skolems(p),
                dict: d.clone(),
                last: true,
            })
            .chain(scheme.preds.iter().zip(params).map(|(p, d)| Given {
                pred: at_skolems(p),
                dict: Dict::Param(d.clone()),
                last: false,
            }))
            .collect();
        let start = self.evidence.len();
        let equalities = map_equalities(&scheme.equalities, |t| {
            t.map_gen(&|i| skolems[i as usize].clone())
        });
        let r = self.with_assumptions(&givens, &equalities, |s| body(s, &ty));
        self.level = outer;
        for (v, old) in saved_scoped {
            match old {
                Some(t) => self.scoped_tvars.insert(v, t),
                None => self.scoped_tvars.remove(&v),
            };
        }
        let r = r.and_then(|_| {
            let mut ps = Vec::new();
            self.solve(outer, &[], &mut ps, false)
        });
        let note = format!(" (in '{name}')");
        self.note_failures(start, &note);
        let r = r.map_err(|e| e + &note);
        if outer == 0 { self.first_failure(r) } else { r }
    }

    /// Infers a group of bindings and makes their types visible: top-level ones in `own_top`,
    /// local ones in the innermost scope.
    fn binding_group(&mut self, decls: &[&CstNode], top: bool) -> R<()> {
        let g = group_decls(decls);
        let mut schemes: BTreeMap<String, Scheme> = BTreeMap::new();
        let mut sig_scoped: BTreeMap<String, Vec<(String, Ty)>> = BTreeMap::new();
        for (n, te) in &g.sigs {
            let (sc, scoped) = self.sig_scheme_with_scoped(te)?;
            schemes.insert(n.clone(), sc);
            if !scoped.is_empty() {
                sig_scoped.insert(n.clone(), scoped);
            }
        }
        let mut sigs: Vec<_> = g.sigs.iter().collect();
        sigs.sort_by_key(|(_, te)| place(te));
        for (n, te) in sigs {
            self.check_unambiguous(place(te), n, &schemes[n])?;
        }
        self.binding_group_inner(&g, &mut schemes, &sig_scoped, top)
    }

    /// Every type variable of the constraints of a signature must be decided by its type
    /// (ADR 0221).
    fn check_unambiguous(&self, here: Place, name: &str, s: &Scheme) -> R<()> {
        if self.extensions.is_on("AllowAmbiguousTypes") {
            return Ok(());
        }
        let decided = self.decided_vars(s);
        let undecided = fundeps::undecided(s, &decided);
        if undecided.is_none()
            && let Some(t) = self.ambiguous_family(s, &decided)
        {
            let e = format!(
                "ambiguous type variable: the type of '{name}' does not decide the types in '{}'",
                display_ty(&t)
            );
            return Err(at_place(here, &e));
        }
        match undecided {
            Some(p) => {
                let p = display_pred(p);
                let e = format!(
                    "ambiguous type variable: the type of '{name}' does not decide the types in '{p}'"
                );
                Err(at_place(here, &e))
            }
            None => Ok(()),
        }
    }

    /// Whether `p` of the inferred `s` is `C a` with a variable that the type of `s` does not
    /// have and that has a default type.
    fn is_defaulted_constraint(&self, s: &Scheme, p: &Pred) -> bool {
        let [Ty::Gen(i)] = p.args[..] else {
            return false;
        };
        let has_var = |t: &Ty| has_gen(t, i);
        let classes: Vec<String> = s
            .preds
            .iter()
            .filter(|q| q.args == p.args)
            .map(|q| q.class.clone())
            .collect();
        !has_var(&s.ty)
            && s.preds
                .iter()
                .all(|q| q.args == p.args || !q.args.iter().any(has_var))
            && self.has_defaulted_classes(&classes)
            && self.default_type(&classes).is_some()
    }

    fn binding_group_inner(
        &mut self,
        g: &Group,
        schemes: &mut BTreeMap<String, Scheme>,
        sig_scoped: &BTreeMap<String, Vec<(String, Ty)>>,
        top: bool,
    ) -> R<()> {
        // The bindings to infer, each under the name of its first variable.
        let mut bindings: BTreeMap<String, Binding> = BTreeMap::new();
        let mut order = Vec::new();
        for (n, cl) in &g.funs {
            if !schemes.contains_key(n) {
                order.push(n.clone());
                bindings.insert(n.clone(), Binding::Fun(n, cl));
            }
        }
        for (i, pb) in g.pats.iter().enumerate() {
            let mut names = BTreeSet::new();
            pattern_binders(pb, &mut names);
            for n in &names {
                if schemes.get(n).is_some_and(|s| !s.preds.is_empty()) {
                    return Err(format!(
                        "unsupported: '{n}' is bound by a pattern and its signature has a class context"
                    ));
                }
            }
            let id = names
                .iter()
                .find(|n| !schemes.contains_key(*n))
                .cloned()
                .unwrap_or_else(|| format!(" pattern {i}"));
            order.push(id.clone());
            bindings.insert(id, Binding::Pat(pb, names));
        }
        let binding_of: BTreeMap<String, String> = bindings
            .iter()
            .flat_map(|(id, b)| b.names().into_iter().map(move |n| (n, id.clone())))
            .filter(|(n, _)| !schemes.contains_key(n))
            .collect();
        // A pattern synonym takes its place among the bindings: a view pattern uses functions, and
        // the functions use the synonym. An explicit builder is checked later (ADR 0270).
        let synonyms: BTreeMap<String, CstNode> = self
            .pat_syn_decls
            .iter()
            .filter(|d| top && !d.has_sig)
            .map(|d| (d.name.clone(), d.pat_rhs.clone()))
            .collect();
        order.extend(synonyms.keys().cloned());
        // A field of a record synonym stands for the synonym. A local variable may have the name of
        // a field, so such a reference must not make a cycle.
        let field_owner: BTreeMap<String, String> = self
            .pat_syn_decls
            .iter()
            .filter(|d| d.is_record && synonyms.contains_key(&d.name))
            .flat_map(|d| d.params.iter().map(|p| (p.clone(), d.name.clone())))
            .collect();
        let nodes = bindings
            .iter()
            .map(|(id, b)| (id, b.clauses()))
            .chain(synonyms.iter().map(|(n, rhs)| (n, vec![rhs])));
        let mut deps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut weak: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (id, clauses) in nodes {
            let mut r = BTreeSet::new();
            let mut views = BTreeSet::new();
            for c in &clauses {
                refs_of_clause(c, &mut r, &mut views);
            }
            if top {
                // `R.f` in `R` is `f`.
                for names in [&mut r, &mut views] {
                    let own: Vec<String> = names
                        .iter()
                        .filter_map(|x| split_qual(x))
                        .filter(|(q, _)| *q == self.module)
                        .map(|(_, base)| base.to_owned())
                        .collect();
                    names.extend(own);
                }
            }
            r.extend(views.into_iter().filter(|x| !binding_of.contains_key(x)));
            let mut fields = BTreeSet::new();
            for c in &clauses {
                field_refs_in(c, &mut fields);
            }
            let owners = |names: &BTreeSet<String>| -> BTreeSet<String> {
                let owners = names.iter().filter_map(|x| field_owner.get(x));
                owners.cloned().collect()
            };
            let mut strong = owners(&fields);
            strong.extend(r.iter().filter_map(|x| {
                let synonym = synonyms.contains_key(x).then_some(x);
                binding_of.get(x).or(synonym).cloned()
            }));
            // The parameters of a record synonym are local to it.
            let mut all = owners(&r);
            all.remove(id);
            all.extend(strong.iter().cloned());
            weak.insert(id.clone(), all);
            deps.insert(id.clone(), strong);
        }
        let cyclic = |c: &Vec<String>| c.len() > 1 && c.iter().any(|n| synonyms.contains_key(n));
        if !sccs(&order, &weak).iter().any(cyclic) {
            deps = weak;
        }
        self.publish(schemes, top, None, true, true);
        for comp in sccs(&order, &deps) {
            match comp.iter().find(|n| synonyms.contains_key(*n)) {
                Some(n) if comp.len() > 1 || deps[n].contains(n) => {
                    return Err(format!("recursive pattern synonym '{n}'"));
                }
                Some(n) => self.infer_pat_syn(n)?,
                None => {
                    let comp: Vec<&Binding> = comp.iter().map(|id| &bindings[id]).collect();
                    self.infer_scc(&comp, schemes, top)?;
                }
            }
        }
        // Bindings with signatures.
        for (n, cl) in &g.funs {
            if !g.sigs.contains_key(n) {
                continue;
            }
            let Some(s) = schemes.get(n).cloned() else {
                continue;
            };
            let scoped = sig_scoped.get(n).map(Vec::as_slice).unwrap_or(&[]);
            if top && self.defers {
                self.pending.insert(n.clone(), scoped.to_vec());
                continue;
            }
            self.check_signature(n, cl, &s, scoped, top)?;
        }
        Ok(())
    }

    /// Checks the function `n` with the equations `cl` against its signature `s`, which brings
    /// the type variables `scoped` into scope.
    fn check_signature(
        &mut self,
        n: &str,
        cl: &[&CstNode],
        s: &Scheme,
        scoped: &[(String, Ty)],
        top: bool,
    ) -> R<()> {
        let stem = crate::lower::clean_hs_sym(n);
        let params: Vec<String> = if top {
            (0..s.preds.len())
                .map(|i| format!("_dict_{stem}_{i}"))
                .collect()
        } else {
            // A nested binding may have the same name.
            s.preds
                .iter()
                .map(|_| {
                    self.fresh_dict += 1;
                    format!("_dict_{stem}_{}", self.fresh_dict)
                })
                .collect()
        };
        if top {
            self.binding_dicts.insert(n.to_owned(), params.clone());
        } else if let Some(c) = cl.first() {
            self.local_dicts.insert(key(c), params.clone());
        }
        self.check_sig_scoped(n, s, &params, scoped, None, &|st, t| st.clauses(cl, t))
    }

    /// Makes `schemes` visible: top-level ones in `own_top`, local ones in the innermost
    /// scope. `group` and `closed` are for `LocalVar`; a type with undecided variables is not
    /// closed.
    fn publish(
        &mut self,
        schemes: &BTreeMap<String, Scheme>,
        top: bool,
        group: Option<usize>,
        closed: bool,
        signed: bool,
    ) {
        for (n, s) in schemes {
            if top {
                if !signed {
                    self.own_unsigned.insert((self.module.clone(), n.clone()));
                }
                if let Some(v) = self.own_top.get_mut(n) {
                    Arc::make_mut(v).scheme = s.clone();
                }
                continue;
            }
            let v = LocalVar {
                scheme: s.clone(),
                signed,
                group,
                closed: closed && self.is_decided(s),
            };
            if let Some(sc) = self.locals.last_mut() {
                sc.insert(n.clone(), v);
            }
        }
    }

    /// Whether the type of `s` has no variables from outside.
    fn is_decided(&self, s: &Scheme) -> bool {
        let mut vs = Vec::new();
        self.zonk(&s.ty).vars(&mut vs);
        for t in s.preds.iter().flat_map(|p| &p.args) {
            self.zonk(t).vars(&mut vs);
        }
        vs.is_empty()
    }

    /// Whether the uses of variables since `start` take no undecided types from outside the
    /// group that binds `names` in the innermost scope.
    fn is_closed_since(&self, start: usize, names: &BTreeSet<String>) -> bool {
        let scopes = self.locals.len();
        self.var_uses[start..].iter().all(|(scope, n)| match scope {
            Some(i) if *i >= scopes || (*i + 1 == scopes && names.contains(n)) => true,
            Some(i) => self.locals[*i].get(n).is_some_and(|v| v.closed),
            None => {
                names.contains(n)
                    || self
                        .own_top
                        .get(n)
                        .is_none_or(|v| self.is_decided(&v.scheme))
            }
        })
    }

    /// Infers the bindings `comp`, which use each other, and generalizes their types.
    fn infer_scc(
        &mut self,
        comp: &[&Binding],
        schemes: &mut BTreeMap<String, Scheme>,
        top: bool,
    ) -> R<()> {
        // The monomorphism restriction: a group with a binding without arguments, or with a
        // pattern, is not overloaded.
        let restricts = self.extensions.is_on("MonomorphismRestriction");
        let restricted = restricts
            && comp.iter().any(|b| match b {
                Binding::Fun(_, cls) => !cls
                    .first()
                    .and_then(|fb| funbind_head(fb))
                    .is_some_and(|(_, args)| args > 0),
                Binding::Pat(..) => true,
            });
        let names: BTreeSet<String> = comp.iter().flat_map(|b| b.names()).collect();
        let uses = self.var_uses.len();

        let group = (!top).then(|| {
            self.local_groups.push(LocalGroup {
                parent: self.enclosing_group,
                scope: self.given_scope,
                quant: Vec::new(),
                params: Vec::new(),
                members: comp
                    .iter()
                    .filter_map(|b| b.clauses().first().map(|c| key(c)))
                    .collect(),
                strict: comp
                    .iter()
                    .any(|b| matches!(b, Binding::Pat(pb, _) if is_strict_binding(pb))),
                uses: Vec::new(),
            });
            self.local_groups.len() - 1
        });
        let enclosing = self.enclosing_group;
        self.enclosing_group = group.or(enclosing);
        let outer = self.level;
        self.level += 1;
        let mut tys: BTreeMap<String, Ty> = BTreeMap::new();
        let mut mono: BTreeMap<String, Scheme> = BTreeMap::new();
        // The variables of patterns that have signatures, with the types for their variables.
        let mut signed: Vec<(String, Vec<Ty>)> = Vec::new();
        for n in &names {
            let t = if let Some(s) = schemes.get(n) {
                let vars: Vec<Ty> = (0..s.ngen).map(|_| self.fresh()).collect();
                let (t, _) = Self::instantiate_at(s, &vars);
                signed.push((n.clone(), vars));
                t
            } else {
                let t = self.fresh();
                mono.insert(n.clone(), Scheme::mono(t.clone()));
                t
            };
            tys.insert(n.clone(), t);
        }
        self.publish(&mono, top, None, false, false);
        let r = comp.iter().try_for_each(|b| match b {
            Binding::Fun(n, cls) => self.clauses(cls, &tys[*n]),
            Binding::Pat(pb, _) => {
                for (n, t) in self.pat_binding(pb)? {
                    self.unify_at(&tys[&n], &t, &format!("the binding of '{n}'"))?;
                }
                Ok(())
            }
        });
        self.level = outer;
        self.enclosing_group = enclosing;
        if r.is_err() && top {
            return self.first_failure(r);
        }
        r?;
        let closed = self.is_closed_since(uses, &names);
        let generalize = top || closed || !self.extensions.is_on("MonoLocalBinds");
        let allow_params = generalize && !restricted;
        // Variables to generalize.
        let mut vs = Vec::new();
        for t in tys.values() {
            self.zonk(t).vars(&mut vs);
        }
        let quant: Vec<u32> = vs
            .into_iter()
            .filter(|v| generalize && self.levels[*v as usize] > outer && !self.rigid[*v as usize])
            .collect();
        let mut params = Vec::new();
        self.solve_or_defer(
            outer,
            generalize.then_some(quant.as_slice()),
            &mut params,
            allow_params,
        )?;
        if top {
            self.first_failure(Ok(()))?;
        }
        // Constrained variables that were not turned into parameters stay monomorphic.
        let constrained: Vec<u32> = self
            .wanted
            .iter()
            .flat_map(|w| {
                let mut v = Vec::new();
                for t in &self.evidence[w.id].pred.args {
                    self.zonk(t).vars(&mut v);
                }
                v
            })
            .collect();
        // A parameter can have variables that the types do not have.
        let mut all_quant = quant;
        for t in params.iter().flat_map(|(p, _)| &p.args) {
            self.zonk(t).vars(&mut all_quant);
        }
        let quant: Vec<u32> = all_quant
            .into_iter()
            .filter(|v| {
                self.prune(&Ty::Var(*v)) == Ty::Var(*v)
                    && self.levels[*v as usize] > outer
                    && !self.rigid[*v as usize]
                    && !constrained.contains(v)
            })
            .collect();
        // Keep the remaining variables at the outer level.
        let mut all = Vec::new();
        for t in tys.values() {
            self.zonk(t).vars(&mut all);
        }
        for v in all {
            if !quant.contains(&v) && self.levels[v as usize] > outer {
                self.levels[v as usize] = outer;
            }
        }
        for (n, vars) in &signed {
            let found: BTreeSet<u32> = vars
                .iter()
                .filter_map(|t| match self.prune(t) {
                    Ty::Var(v) if !self.rigid[v as usize] && self.levels[v as usize] > outer => {
                        Some(v)
                    }
                    _ => None,
                })
                .collect();
            if found.len() < vars.len() {
                return Err(format!(
                    "the type of '{n}' is less general than its signature"
                ));
            }
        }
        let (equal, params): (Vec<_>, Vec<_>) =
            params.into_iter().partition(|(p, _)| p.class == EQUAL);
        let of_scheme = |p: &Pred| p.map(|t| gen_over(&self.zonk(t), 0, &quant));
        let preds: Vec<Pred> = params.iter().map(|(p, _)| of_scheme(p)).collect();
        let (_, equalities) = split_equalities(equal.iter().map(|(p, _)| of_scheme(p)).collect());
        let dicts: Vec<String> = params.iter().map(|(_, d)| d.clone()).collect();
        let mut inferred = BTreeMap::new();
        for n in mono.keys() {
            let s = Scheme {
                ngen: quant.len() as u32,
                preds: preds.clone(),
                equalities: equalities.clone(),
                ty: gen_over(&self.zonk(&tys[n]), 0, &quant),
            };
            inferred.insert(n.clone(), s);
            if top {
                self.binding_dicts.insert(n.clone(), dicts.clone());
            }
        }
        let mut in_order: Vec<_> = comp
            .iter()
            .filter_map(|b| b.clauses().first().copied().map(|c| (c, b.names())))
            .flat_map(|(c, names)| names.into_iter().map(move |n| (c, n)))
            .filter_map(|(c, n)| inferred.get_key_value(&n).map(|(n, s)| (c, n, s)))
            .collect();
        in_order.sort_by_key(|(c, ..)| place(c));
        for (clause, n, s) in in_order {
            // All bindings of the group take the dictionaries of all. A use of this one takes
            // the default types for the variables that only the others have.
            let mut own = s.clone();
            own.preds.retain(|p| !self.is_defaulted_constraint(s, p));
            self.check_unambiguous(place(clause), n, &own)?;
        }
        let group = group.filter(|_| !params.is_empty());
        if let Some(i) = group {
            for m in self.local_groups[i].members.clone() {
                self.local_dicts.insert(m, dicts.clone());
            }
            self.local_groups[i].quant = quant;
            self.local_groups[i].params = params;
        }
        self.publish(&inferred, top, group, closed, false);
        schemes.extend(inferred);
        Ok(())
    }

    /// A group of local bindings whose uses all have the same types and dictionaries takes no
    /// dictionaries: its body has those types (ADR 0221). So a function that is used at one
    /// type is as fast as before it was generalized.
    fn fix_local_groups(&mut self) {
        let given_names: BTreeSet<String> = self
            .given_scopes
            .iter()
            .flat_map(|s| s.givens.iter().flat_map(|g| g.dict.params()))
            .map(str::to_owned)
            .collect();
        // A group that gets its types can decide the types of the uses in it.
        let mut open: Vec<usize> = (0..self.local_groups.len())
            .rev()
            .filter(|i| !self.local_groups[*i].params.is_empty())
            .collect();
        loop {
            let before = open.len();
            open.retain(|i| !self.fix_local_group(*i, &given_names));
            if open.len() == before {
                return;
            }
        }
    }

    /// Fixes the types and the dictionaries of the local group `i`, if all its uses have the
    /// same ones.
    fn fix_local_group(&mut self, i: usize, given_names: &BTreeSet<String>) -> bool {
        let Some(types) = self.common_types(i, given_names) else {
            return false;
        };
        let group = &self.local_groups[i];
        for (v, t) in types {
            self.subst[v as usize] = Some(t);
        }
        for ((_, name), id) in group.params.iter().zip(&group.uses[0].1) {
            self.fixed_params.insert(name.clone(), *id);
        }
        self.unpassed
            .extend(group.uses.iter().flat_map(|(_, ids)| ids));
        for m in &group.members {
            self.local_dicts.remove(m);
        }
        true
    }

    /// The types of the constrained variables of the local group `i`, if all its uses have the
    /// same ones and the definition can use their dictionaries.
    fn common_types(&self, i: usize, given_names: &BTreeSet<String>) -> Option<Vec<(u32, Ty)>> {
        let group = &self.local_groups[i];
        if group.strict {
            return None;
        }
        let mut constrained = Vec::new();
        for t in group.params.iter().flat_map(|(p, _)| &p.args) {
            t.vars(&mut constrained);
        }
        let of_use = |(types, ids): &(Vec<Ty>, Vec<usize>)| {
            let types: Vec<(u32, Ty)> = group
                .quant
                .iter()
                .zip(types)
                .filter(|(v, _)| constrained.contains(v))
                .map(|(v, t)| (*v, self.zonk(t)))
                .collect();
            let dicts = ids
                .iter()
                .map(|id| self.finalize(*id).ok())
                .collect::<Option<Vec<Dict>>>()?;
            Some((types, dicts))
        };
        let (types, dicts) = of_use(group.uses.first()?)?;
        if !group
            .uses
            .iter()
            .all(|u| of_use(u).is_some_and(|(t, d)| t == types && d == dicts))
        {
            return None;
        }
        let around: Vec<usize> =
            std::iter::successors(group.parent, |g| self.local_groups[*g].parent).collect();
        let is_inside = |has: &dyn Fn(&LocalGroup) -> bool| {
            self.local_groups
                .iter()
                .enumerate()
                .any(|(j, g)| !around.contains(&j) && has(g))
        };
        let mut vars = Vec::new();
        for (_, t) in &types {
            t.vars(&mut vars);
        }
        let known_types = vars.iter().all(|v| !is_inside(&|g| g.quant.contains(v)));
        let known_dicts = dicts.iter().flat_map(Dict::params).all(|n| {
            if given_names.contains(n) {
                self.givens_of(group.scope)
                    .any(|g| g.dict.params().contains(&n))
            } else {
                !is_inside(&|g| g.params.iter().any(|(_, m)| m == n))
            }
        });
        (known_types && known_dicts).then_some(types)
    }

    /// Infers local declarations (`let`, `where`), then `body` in their scope.
    fn local_bindings<T>(
        &mut self,
        decls: &[&CstNode],
        body: impl FnOnce(&mut Self) -> R<T>,
    ) -> R<T> {
        check_scope(decls)?;
        let g = group_decls(decls);
        let mut names: BTreeSet<String> = g.funs.into_iter().map(|(n, _)| n).collect();
        for pb in g.pats {
            pattern_binders(pb, &mut names);
        }
        self.number_locals(names);
        for (op, fixity) in declared_fixities(decls) {
            let number = self.local_numbers.last().and_then(|m| m.get(&op));
            if let Some(number) = number {
                self.local_fixities
                    .insert(FixityKey::Local(*number), fixity);
            }
        }
        self.locals.push(BTreeMap::new());
        let r = self.binding_group(decls, false).and_then(|()| body(self));
        self.locals.pop();
        self.local_numbers.pop();
        r
    }
}

// ---------------------------------------------------------------------------
// Modules
// ---------------------------------------------------------------------------

/// A parsed module of the program.
pub struct ModSrc<'a> {
    pub name: String,
    /// The module's symbol prefix (ADR 0281).
    pub sym: String,
    pub root: &'a CstNode,
    pub is_lib: bool,
    /// The extensions that are on in the module.
    pub extensions: ExtensionSet,
    /// Methods every instance must define (`MIMOID_REQUIRED`).
    pub required: &'a BTreeSet<String>,
}

/// Modules a module imports, with the implicit `Prelude`.
pub fn imports_of(root: &CstNode) -> Vec<String> {
    let mut out: Vec<String> = top_decls(root)
        .iter()
        .filter_map(|td| td.child_rule("ImportDecl"))
        .filter_map(|imp| imp.child_rule("ModId").map(text))
        .collect();
    let mod_name = root.child_rule("ModId").map(text).unwrap_or_default();
    if mod_name != "Prelude" && mod_name != "GHC.Prim" && !out.iter().any(|m| m == "Prelude") {
        out.push("Prelude".to_owned());
    }
    out
}

pub fn top_decls(root: &CstNode) -> Vec<&CstNode> {
    root.child_rule("Block")
        .map(|b| b.child_rules("TopDecl"))
        .unwrap_or_default()
}

/// The fixity declarations among `decls`: each operator with its fixity.
pub(crate) fn declared_fixities(decls: &[&CstNode]) -> Vec<(String, Fixity)> {
    let mut out = Vec::new();
    for fd in decls.iter().filter_map(|d| d.child_rule("FixDecl")) {
        let assoc = if fd.has_token("infixl") {
            Assoc::Left
        } else if fd.has_token("infixr") {
            Assoc::Right
        } else {
            Assoc::Non
        };
        let prec: u8 = fd
            .child_rule("IntLit")
            .and_then(|i| text(i).parse().ok())
            .unwrap_or(9);
        let ops = fd.child_rules("Operator").into_iter();
        let ops = ops.chain(fd.child_rules("VarId")).map(text);
        out.extend(ops.map(|o| (o, (prec, assoc))));
    }
    out
}

/// The fixities that a module declares, at the top level and in its classes.
fn module_fixities(module: &str, decls: &[&CstNode]) -> Fixities {
    let in_classes = decls
        .iter()
        .filter_map(|td| td.child_rule("ClassDecl")?.child_rule("ClassBody"))
        .filter_map(|cb| cb.child_rule("BlockAfter"))
        .flat_map(|ba| declared_fixities(&ba.child_rules("TopDecl")));
    declared_fixities(decls)
        .into_iter()
        .chain(in_classes)
        .map(|(op, fixity)| (FixityKey::Global(module.to_owned(), op), fixity))
        .collect()
}

/// The symbol of a top-level value, as the lowering names it.
pub fn fn_symbol(m: &ModSrc, raw: &str, _exported: bool) -> String {
    qualify_fn_symbol(&m.sym, raw)
}

pub(crate) fn qualify_fn_symbol(mod_sym: &str, raw: &str) -> String {
    format!("{mod_sym}__{}", symbol_part(raw))
}

enum ExportItemSpec {
    /// Whether the name follows the word `type`, which an operator needs.
    Entity(String, Option<SubSpec>, bool),
    /// `pattern P` (ADR 0202).
    Pattern(String),
    Module(String),
}

/// The names in the parentheses of `T(.., a, b)`.
struct SubSpec {
    /// Whether `..` is there.
    all: bool,
    names: Vec<String>,
}

fn export_set(root: &CstNode) -> Option<Vec<ExportItemSpec>> {
    let el = root.child_rule("ExportList")?;
    Some(
        el.child_rules("ExportItem")
            .iter()
            .filter_map(|ei| {
                if let Some(mid) = ei.child_rule("ModId") {
                    return Some(ExportItemSpec::Module(text(mid)));
                }
                if let Some(c) = ei.child_rule("QConId") {
                    return Some(ExportItemSpec::Pattern(text(c)));
                }
                let qn = ei.child_rule("QName")?;
                let n = name_of(qn);
                let subs = SubSpec {
                    all: ei
                        .children
                        .iter()
                        .any(|c| c.is_token && c.text.trim() == ".."),
                    names: ei
                        .child_rules("ExportSub")
                        .iter()
                        .map(|s| name_of(s))
                        .collect(),
                };
                let listed = subs.all || !subs.names.is_empty();
                let is_type = ei.has_token("type");
                Some(ExportItemSpec::Entity(n, listed.then_some(subs), is_type))
            })
            .collect(),
    )
}

pub fn is_exported(root: &CstNode, raw: &str) -> bool {
    match export_set(root) {
        None => true,
        Some(ex) => {
            let self_mod = root
                .child_rule("ModId")
                .map(text)
                .unwrap_or_else(|| "Main".to_owned());
            ex.iter().any(|item| match item {
                ExportItemSpec::Entity(n, _, is_type) => n == raw && !is_type,
                ExportItemSpec::Pattern(n) => n == raw,
                ExportItemSpec::Module(m) => m == &self_mod,
            })
        }
    }
}

/// What the inference of a base library module leaves for its bodies that are inferred only if
/// the program uses them (ADR 0283): the names in scope, and the instances that the module sees.
#[derive(Default)]
pub struct ModuleEnv {
    module: String,
    module_sym: String,
    extensions: ExtensionSet,
    scope: Scope,
    own_top: BTreeMap<String, Arc<ValInfo>>,
    /// The instances of each class. Those of later modules are not in it.
    class_instances: BTreeMap<String, Vec<usize>>,
    defaults: Vec<Ty>,
    /// See [`Infer::dependent_classes`].
    dependent_classes: BTreeSet<String>,
    /// The functions with signatures, whose bodies are not inferred yet, with the type
    /// variables that the signature brings into scope.
    pending: BTreeMap<String, Vec<(String, Ty)>>,
}

/// A body of a base library module that is inferred on its own.
#[derive(Clone, Copy, Debug)]
pub enum LibBody<'a> {
    /// The function of this name.
    Fun(&'a str),
    /// The default of a method, by class and with the body of the class.
    Default(&'a str, &'a CstNode, &'a str),
    /// A method of the instance with this index and this body.
    Method(usize, &'a CstNode, &'a str),
}

impl ModuleEnv {
    /// Whether the body of the function `name` waits for its first use.
    pub fn is_pending(&self, name: &str) -> bool {
        self.pending.contains_key(name)
    }

    /// Infers one body, which has the equations `clauses`.
    pub fn infer_body(
        &mut self,
        prog: &Program,
        body: LibBody,
        clauses: &[&CstNode],
    ) -> Result<TypeInfo, String> {
        let mut inf = Infer::new(prog, std::mem::take(self));
        match body {
            LibBody::Fun(name) => {
                let scheme = inf
                    .own_top
                    .get(name)
                    .map(|v| v.scheme.clone())
                    .ok_or_else(|| format!("internal: no signature of '{name}'"))?;
                let scoped = inf.pending.get(name).cloned().unwrap_or_default();
                inf.check_signature(name, clauses, &scheme, &scoped, true)?;
            }
            LibBody::Default(class, cb, m) => {
                let sig = body_decls(cb).sigs.get(m).copied();
                inf.check_default(class, cb, sig, m, clauses)?;
            }
            LibBody::Method(i, ib, m) => {
                let sig = body_decls(ib).sigs.get(m).copied();
                inf.check_instance_method(i, ib, sig, m, clauses)?;
            }
        }
        inf.finish_constraints()?;
        let mut info = TypeInfo::default();
        inf.finish_bodies(&mut info)?;
        *self = inf.into_env();
        Ok(info)
    }
}

impl<'p> Infer<'p> {
    fn new(prog: &'p Program, env: ModuleEnv) -> Self {
        Infer {
            prog,
            module: env.module,
            module_sym: env.module_sym,
            scope: env.scope,
            own_top: env.own_top,
            subst: Vec::new(),
            levels: Vec::new(),
            rigid: Vec::new(),
            instantiated: Vec::new(),
            uses_forall: false,
            hint: None,
            quantified_args: HashMap::new(),
            level: 0,
            wanted: Vec::new(),
            evidence: Vec::new(),
            given_scopes: vec![GivenScope::default()],
            has_closed_scopes: false,
            has_assumed_vars: false,
            families: prog.families.clone(),
            own_family_instances: Vec::new(),
            own_ctors: BTreeSet::new(),
            reductions: std::cell::Cell::new(0),
            has_class_equalities: prog.classes.values().any(|c| !c.equalities.is_empty()),
            expanded: BTreeSet::new(),
            stuck: Vec::new(),
            here: (0, 0),
            given_scope: 0,
            solved: BTreeMap::new(),
            led_to: BTreeMap::new(),
            failed: BTreeMap::new(),
            class_instances: env.class_instances,
            locals: Vec::new(),
            local_numbers: Vec::new(),
            is_binding_pattern: false,
            top_bindings: BTreeSet::new(),
            hides_top_bindings: false,
            static_scope: 0,
            next_local_number: 0,
            local_fixities: Fixities::new(),
            op_fixities: HashMap::new(),
            scoped_tvars: BTreeMap::new(),
            binds_types: true,
            type_args: Vec::new(),
            own_ctor_type_args: BTreeMap::new(),
            own_unsigned: BTreeSet::new(),
            occ_raw: Vec::new(),
            wild_records_raw: Vec::new(),
            lit_raw: Vec::new(),
            litpat_raw: Vec::new(),
            strlitpat_raw: Vec::new(),
            lazy_raw: Vec::new(),
            pat_bind_raw: Vec::new(),
            enum_raw: Vec::new(),
            do_raw: Vec::new(),
            do_fail_raw: Vec::new(),
            types_raw: Vec::new(),
            binding_dicts: BTreeMap::new(),
            local_dicts: HashMap::new(),
            pattern_dicts: HashMap::new(),
            pattern_givens: Vec::new(),
            pat_left: None,
            opened_patterns: 0,
            failable_patterns: 0,
            local_groups: Vec::new(),
            enclosing_group: None,
            fixed_params: BTreeMap::new(),
            unpassed: BTreeSet::new(),
            defaults: env.defaults,
            var_uses: Vec::new(),
            main: None,
            fresh_dict: 0,
            extensions: env.extensions,
            new_instances: Vec::new(),
            new_versions: specialize::Versions::default(),
            instance_places: Vec::new(),
            new_classes: BTreeMap::new(),
            dependent_classes: env.dependent_classes,
            imports: Vec::new(),
            unchecked_ctors: Vec::new(),
            own_class_params: BTreeMap::new(),
            own_roles: BTreeMap::new(),
            imported_quals: BTreeSet::new(),
            pat_syn_decls: Vec::new(),
            own_pat_syns: Vec::new(),
            foreign_types: BTreeMap::new(),
            cases_lambdas: BTreeSet::new(),
            synonym_updates_raw: Vec::new(),
            record_updates_raw: Vec::new(),
            bundled: BTreeMap::new(),
            defers: false,
            is_lib: false,
            pending: env.pending,
        }
    }

    fn into_env(self) -> ModuleEnv {
        ModuleEnv {
            module: self.module,
            module_sym: self.module_sym,
            extensions: self.extensions,
            scope: self.scope,
            own_top: self.own_top,
            class_instances: self.class_instances,
            defaults: self.defaults,
            dependent_classes: self.dependent_classes,
            pending: self.pending,
        }
    }
}

/// The declarations in the body of a class or an instance.
pub(crate) fn body_decls(body: &CstNode) -> Group<'_> {
    let decls = body
        .child_rule("BlockAfter")
        .map(|b| b.child_rules("TopDecl"))
        .unwrap_or_default();
    group_decls(&decls)
}

/// Infers one module: adds its classes, instances and interface to `prog`, and returns
/// what the lowering needs. With `defers`, the bodies of functions with signatures, of default
/// methods and of instance methods are left for [`ModuleEnv::infer_body`].
pub fn infer_module(
    prog: &mut Program,
    m: &ModSrc,
    defers: bool,
) -> Result<(TypeInfo, Option<ModuleEnv>), String> {
    let decls = top_decls(m.root);
    prog.fixities.extend(module_fixities(&m.name, &decls));
    let mut class_instances: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (id, i) in prog.instances.iter().enumerate() {
        class_instances.entry(i.class.clone()).or_default().push(id);
    }
    let env = ModuleEnv {
        module: m.name.clone(),
        module_sym: m.sym.clone(),
        extensions: m.extensions.clone(),
        class_instances,
        defaults: standard_defaults(),
        ..ModuleEnv::default()
    };
    let mut inf = Infer::new(prog, env);
    inf.defers = defers;
    inf.imports = imports_of(m.root);
    inf.is_lib = m.is_lib;
    inf.import_scope(&decls)?;
    if m.name == "GHC.Exts" {
        for (cname, arg_ty, ty) in [
            ("I#", "GHC.Exts.Int#", "Prelude.Int"),
            ("W#", "GHC.Exts.Word#", "Prelude.Word"),
            ("C#", "GHC.Exts.Char#", "Prelude.Char"),
            ("D#", "GHC.Exts.Double#", "Prelude.Double"),
            ("F#", "GHC.Exts.Float#", "Prelude.Float"),
        ] {
            let scheme = Scheme::mono(fun(tcon(arg_ty), tcon(ty)));
            let ci = Arc::new(CtorInfo {
                name: cname.to_owned(),
                module: "GHC.Exts".to_owned(),
                type_name: ty.to_owned(),
                scheme: scheme.clone(),
                fields: Vec::new(),
                strict_fields: vec![true],
                hidden_vars: 0,
                is_newtype: false,
                arity: 1,
                is_infix: false,
                siblings: vec![cname.to_owned()],
            });
            inf.scope
                .ctors
                .entry(cname.to_owned())
                .or_default()
                .push(ci.clone());
            inf.scope
                .ctors
                .entry(format!("GHC.Exts.{cname}"))
                .or_default()
                .push(ci);
            let vi = Arc::new(ValInfo {
                name: cname.to_owned(),
                module: "GHC.Exts".to_owned(),
                scheme,
                kind: ValKind::Ctor,
            });
            inf.scope
                .values
                .entry(cname.to_owned())
                .or_default()
                .push(vi.clone());
            inf.scope
                .values
                .entry(format!("GHC.Exts.{cname}"))
                .or_default()
                .push(vi);
        }
    }
    if m.name == "Data.ByteString.Internal" {
        let scheme = Scheme::mono(funs(
            vec![
                tapp(tcon("GHC.ForeignPtr.ForeignPtr"), tcon("GHC.Word.Word8")),
                tcon("Prelude.Int"),
            ],
            tcon("Data.ByteString.Internal.ByteString"),
        ));
        let ci = Arc::new(CtorInfo {
            name: "BS".to_owned(),
            module: "Data.ByteString.Internal".to_owned(),
            type_name: "Data.ByteString.Internal.ByteString".to_owned(),
            scheme: scheme.clone(),
            fields: Vec::new(),
            strict_fields: vec![true, true],
            hidden_vars: 0,
            is_newtype: false,
            arity: 2,
            is_infix: false,
            siblings: vec!["BS".to_owned()],
        });
        inf.scope
            .ctors
            .entry("BS".to_owned())
            .or_default()
            .push(ci.clone());
        inf.scope
            .ctors
            .entry("Data.ByteString.Internal.BS".to_owned())
            .or_default()
            .push(ci);
        let vi = Arc::new(ValInfo {
            name: "BS".to_owned(),
            module: "Data.ByteString.Internal".to_owned(),
            scheme,
            kind: ValKind::Ctor,
        });
        inf.scope
            .values
            .entry("BS".to_owned())
            .or_default()
            .push(vi.clone());
        inf.scope
            .values
            .entry("Data.ByteString.Internal.BS".to_owned())
            .or_default()
            .push(vi);
    }
    check_module(&decls, m.extensions.is_on("DuplicateRecordFields"))?;
    let decl_info = inf.declare(m, &decls)?;
    let typeable_from = inf.prog.instances.len() + inf.new_instances.len();
    inf.declare_typeable(m, &decls);
    inf.check_bindings(m, &decls, &decl_info)?;
    let n_old = inf.prog.instances.len();
    let mut info = inf.finish()?;
    let first = typeable_from - n_old;
    info.typeable_instances = info.module_instances.split_off(first);
    inf.close_top_types();
    inf.close_pat_syns();
    let iface = inf.interface(m)?;
    let own_ctors: Vec<Arc<CtorInfo>> = inf
        .scope
        .ctors
        .values()
        .flatten()
        .filter(|c| c.module == m.name && c.name != ":")
        .cloned()
        .collect();
    let own_pat_syns: Vec<PatSynInfo> = inf.own_pat_syns.clone();
    let new_classes = std::mem::take(&mut inf.new_classes);
    let new_instances = std::mem::take(&mut inf.new_instances);
    let new_versions = std::mem::take(&mut inf.new_versions);
    let ctor_type_args = std::mem::take(&mut inf.own_ctor_type_args);
    let unsigned = std::mem::take(&mut inf.own_unsigned);
    let roles = std::mem::take(&mut inf.own_roles);
    let imports = std::mem::take(&mut inf.imports);
    let families = std::mem::take(&mut inf.families);
    let family_instances = std::mem::take(&mut inf.own_family_instances);
    let env = inf.into_env();
    prog.families = families;
    for i in family_instances {
        let of_family = prog.family_instances.entry(i.family.clone());
        of_family.or_default().push(i);
    }
    prog.ctor_type_args.extend(ctor_type_args);
    prog.unsigned.extend(unsigned);
    prog.roles.extend(roles);
    prog.classes.extend(new_classes);
    prog.instances.extend(new_instances);
    prog.versions.extend(new_versions);
    prog.imports.insert(m.name.clone(), imports);
    prog.ifaces.insert(m.name.clone(), iface);
    for c in own_ctors {
        prog.ctors.insert((c.module.clone(), c.name.clone()), c);
    }
    for ps in own_pat_syns {
        prog.pat_syns
            .insert((ps.module.clone(), ps.name.clone()), ps);
    }
    Ok((info, defers.then_some(env)))
}

/// Fails if `decls`, which are not those of a class, have a default signature.
fn check_no_default_sigs(decls: &[&CstNode]) -> R<()> {
    match decls.iter().find_map(|td| td.child_rule("DefaultSig")) {
        Some(ds) => Err(at_place(
            place(ds),
            "a default signature belongs in a class declaration",
        )),
        None => Ok(()),
    }
}

/// The default signature of the method `name` in the class `cb`.
fn default_sig<'a>(cb: &'a CstNode, name: &str) -> Option<&'a CstNode> {
    let decls = cb.child_rule("BlockAfter")?.child_rules("TopDecl");
    decls
        .into_iter()
        .filter_map(|td| td.child_rule("DefaultSig"))
        .find(|ds| ds.child_rule("VarName").is_some_and(|n| name_of(n) == name))
}

/// The type of a method of `ci` with the constraint of the class.
fn with_class(ci: &ClassInfo, method: &Scheme) -> Scheme {
    let own = Pred {
        class: ci.name.clone(),
        args: (0..ci.params).map(Ty::Gen).collect(),
    };
    Scheme {
        preds: std::iter::once(own)
            .chain(method.preds.iter().cloned())
            .collect(),
        ..method.clone()
    }
}

/// Whether two types of methods are equal up to the names of the variables that are not the
/// first `params`, those of the class.
fn same_method_type(params: u32, a: &Ty, b: &Ty) -> bool {
    let renames = |a: &Ty, b: &Ty| {
        let mut sub = (0..params).map(|i| (i, Ty::Gen(i))).collect();
        match_head(a, b, &mut sub)
    };
    renames(a, b) && renames(b, a)
}

/// The types of a module without a `default` declaration.
fn standard_defaults() -> Vec<Ty> {
    vec![tcon("Prelude.Integer"), tcon("Prelude.Double")]
}

/// Where an instance is and what holds there, for the defaults of its methods.
struct InstanceHead<'a> {
    node: &'a CstNode,
    class: &'a ClassInfo,
    /// The types of the head.
    heads: &'a [Ty],
    givens: &'a [Given],
    equalities: &'a [(Ty, Ty)],
}

/// The class of the types at run time (ADR 0190).
pub(crate) const TYPEABLE: &str = "GHC.Internal.Exception.Typeable";

/// The number of components of the largest tuple with an instance of `Typeable`.
const MAX_TYPEABLE_TUPLE: usize = 64;

struct DeclInfo<'a> {
    /// Instance declarations of this module with their instance index.
    instances: Vec<(usize, &'a CstNode)>,
    /// Class declarations with default methods.
    classes: Vec<(String, &'a CstNode)>,
}

impl<'p> Infer<'p> {
    fn import_scope(&mut self, decls: &[&CstNode]) -> R<()> {
        let mut imports: Vec<&CstNode> = decls
            .iter()
            .filter_map(|td| td.child_rule("ImportDecl"))
            .collect();
        let explicit_prelude = imports
            .iter()
            .any(|i| i.child_rule("ModId").map(text).as_deref() == Some("Prelude"));
        if self.module != "Prelude" && self.module != "GHC.Prim" && !explicit_prelude {
            // Match GHC base's Prelude export list: Foldable's `fold`, `foldMap'`, `foldr'` and
            // `toList` are re-exported from Data.Foldable and `stimes` from Data.Semigroup, not
            // brought into scope implicitly by Prelude, so `GHC.Exts.toList` / `Data.Map.toList`
            // / `Data.Set.toList` do not collide.
            let hidden = |name: &str| ImportItemSpec::Entity {
                name: name.to_owned(),
                is_type: false,
                subs: ImportSubs::Absent,
            };
            self.import_one(
                "Prelude",
                false,
                None,
                Some((
                    true,
                    Vec::from(["fold", "foldMap'", "foldr'", "toList", "stimes"].map(hidden)),
                )),
            )?;
        }
        if self.module != "Prelude" && self.module != "GHC.Prim" {
            // For derived instances (crate::derive).
            self.import_one("Prelude", true, Some("MimoidDerive"), None)?;
            for (class, module, scope) in [
                ("Ix", "GHC.Ix", "MimoidDerive"),
                ("Read", READ_INTERNAL, "MimoidDerive"),
                ("Generic", GENERICS, "MimoidDerive.Generics"),
                ("Generic1", GENERICS, "MimoidDerive.Generics"),
                ("Data", "Data.Data", "MimoidDerive"),
            ] {
                if derives(decls, class) && self.prog.ifaces.contains_key(module) {
                    self.import_one(module, true, Some(scope), None)?;
                }
            }
            let implied: Vec<&str> = crate::sugar::implied_modules(&self.extensions).collect();
            for module in implied {
                if self.prog.ifaces.contains_key(module) {
                    self.import_one(module, true, Some(crate::sugar::SCOPE), None)?;
                }
            }
        }
        self.scope.add_ctor(
            ":".to_owned(),
            Arc::new(CtorInfo {
                name: ":".to_owned(),
                module: "Prelude".to_owned(),
                type_name: "[]".to_owned(),
                scheme: Scheme {
                    ngen: 1,
                    preds: Vec::new(),
                    equalities: Vec::new(),
                    ty: funs(vec![Ty::Gen(0), list(Ty::Gen(0))], list(Ty::Gen(0))),
                },
                fields: Vec::new(),
                strict_fields: vec![false, false],
                hidden_vars: 0,
                is_newtype: false,
                arity: 2,
                is_infix: true,
                siblings: vec!["[]".to_owned(), ":".to_owned()],
            }),
        );
        for imp in imports.drain(..) {
            let mods: Vec<String> = imp.child_rules("ModId").iter().map(|x| text(x)).collect();
            let module = mods[0].clone();
            let alias = mods.get(1).cloned();
            let qualified = imp.has_token("qualified");
            let spec = imp.child_rule("ImportSpec").map(|s| {
                let hiding = s.has_token("hiding");
                let items: Vec<ImportItemSpec> = s
                    .child_rules("ImportItem")
                    .iter()
                    .filter_map(|it| {
                        if let Some(c) = it.child_rule("ConId") {
                            return Some(ImportItemSpec::Pattern(text(c)));
                        }
                        let name = name_of(it.child_rule("Name")?);
                        let subs = if it
                            .children
                            .iter()
                            .any(|c| c.is_token && c.text.trim() == "..")
                        {
                            ImportSubs::All
                        } else {
                            let listed: Vec<String> = it
                                .child_rules("ImportSub")
                                .iter()
                                .map(|s| name_of(s))
                                .collect();
                            if it.child_rule("LParen").is_some() {
                                ImportSubs::Listed(listed)
                            } else {
                                ImportSubs::Absent
                            }
                        };
                        Some(ImportItemSpec::Entity {
                            name,
                            is_type: it.has_token("type"),
                            subs,
                        })
                    })
                    .collect();
                (hiding, items)
            });
            self.import_one(&module, qualified, alias.as_deref(), spec)?;
        }
        Ok(())
    }

    fn import_one(
        &mut self,
        module: &str,
        qualified: bool,
        alias: Option<&str>,
        spec: Option<ImportSpec>,
    ) -> R<()> {
        let mut iface = self
            .prog
            .ifaces
            .get(module)
            .cloned()
            .ok_or_else(|| format!("unknown module '{module}'"))?;
        if module == "Prelude" && alias != Some("MimoidDerive") && !is_library(&self.module) {
            // Names that GHC's Prelude does not export: those of `is_hidden_in_prelude` and the
            // names of `Data.Ratio` (ADR 0188).
            let of_ratio = ["%", "numerator", "denominator", "approxRational"];
            iface
                .values
                .retain(|n, _| !is_hidden_in_prelude(n) && !of_ratio.contains(&n.as_str()));
            iface
                .ctors
                .retain(|n, _| !is_hidden_in_prelude(n) && n != ":%");
            iface
                .types
                .retain(|n, _| !is_hidden_in_prelude(n) && n != "Ratio");
            iface.type_subs.remove("Ratio");
            for class in ["Floating", "Read", "Semigroup"] {
                if let Some(subs) = iface.type_subs.get_mut(class) {
                    subs.retain(|n| !is_hidden_in_prelude(n));
                }
            }
        }
        if !self.is_lib {
            iface.hide_library_only();
        }
        let q = alias.unwrap_or(module).to_owned();
        if !alias.is_some_and(|a| a == "MimoidDerive" || a.starts_with(crate::derive::P)) {
            self.imported_quals.insert(q.clone());
        }
        // Which names are imported: listed ones (with their constructors and fields) or
        // all but hidden ones.
        // ADR 0236: resolve each listed name by kind.
        let mut vals: BTreeSet<String> = BTreeSet::new();
        let mut cons: BTreeSet<String> = BTreeSet::new();
        let mut tys: BTreeSet<String> = BTreeSet::new();
        let hiding = spec.as_ref().is_none_or(|s| s.0);
        if let Some((_, items)) = &spec {
            let by = format!("imported by '{}'", self.module);
            let note = if is_library(module) {
                format!(" ({by}; mimoid may not have it yet)")
            } else {
                format!(" ({by})")
            };
            for item in items {
                let (n, is_type, subs) = match item {
                    ImportItemSpec::Entity {
                        name: n,
                        is_type,
                        subs,
                    } => (n, *is_type, subs),
                    ImportItemSpec::Pattern(n) => {
                        if !hiding
                            && !iface.ctors.contains_key(n)
                            && !iface.pat_syns.contains_key(n)
                        {
                            return Err(format!(
                                "module '{module}' does not export pattern '{n}'{note}"
                            ));
                        }
                        cons.insert(n.clone());
                        continue;
                    }
                };
                if is_type && !iface.types.contains_key(n) {
                    if hiding {
                        continue;
                    }
                    return Err(format!("module '{module}' does not export '{n}'{note}"));
                }
                if !is_type && !is_conname(n) && !n.starts_with(':') && iface.values.contains_key(n)
                {
                    vals.insert(n.clone());
                } else if iface.types.contains_key(n) {
                    tys.insert(n.clone());
                    if hiding && !is_type && matches!(subs, ImportSubs::Absent) {
                        cons.insert(n.clone());
                    }
                } else if hiding {
                    cons.insert(n.clone());
                } else if iface.pat_syns.contains_key(n) {
                    return Err(format!(
                        "'{n}' is a pattern synonym in module '{module}'; import it as 'pattern {n}' ({by})"
                    ));
                } else if let Some(c) = iface.ctors.get(n) {
                    let t = c.type_name.rsplit('.').next().unwrap_or_default();
                    return Err(format!(
                        "'{n}' is a constructor of '{t}' in module '{module}'; import it as '{t}({n})' ({by})"
                    ));
                } else {
                    return Err(format!("module '{module}' does not export '{n}'{note}"));
                }
                let have = iface.type_subs.get(n).cloned().unwrap_or_default();
                let subs = match subs {
                    ImportSubs::Absent => Vec::new(),
                    ImportSubs::All => have.clone(),
                    ImportSubs::Listed(names) => names.clone(),
                };
                for s in subs {
                    if !have.contains(&s) {
                        if hiding {
                            continue;
                        }
                        return Err(format!(
                            "module '{module}' does not export '{n}({s})'{note}"
                        ));
                    }
                    let is_associated = |t: &TypeEntity| match (t, &iface.types[n]) {
                        (TypeEntity::Family { class, .. }, TypeEntity::Class { qual }) => {
                            class.as_ref() == Some(qual)
                        }
                        _ => false,
                    };
                    if iface.types.get(&s).is_some_and(is_associated) {
                        tys.insert(s);
                    } else if is_conname(&s) || s.starts_with(':') {
                        cons.insert(s);
                    } else {
                        vals.insert(s);
                    }
                }
            }
        }
        let has_spec = spec.is_some();
        let pick = |set: &BTreeSet<String>, n: &str| !has_spec || set.contains(n) != hiding;
        for (n, v) in &iface.values {
            // The builder of a pattern synonym goes with the synonym.
            let unq_ok = pick(if is_conname(n) { &cons } else { &vals }, n);
            if !qualified && unq_ok {
                self.scope.add_value(n.clone(), v.clone());
            }
            if unq_ok || spec.is_none() {
                self.scope.add_value(format!("{q}.{n}"), v.clone());
            }
        }
        for (n, c) in &iface.ctors {
            let ok = pick(&cons, n);
            if !qualified && ok {
                self.scope.add_ctor(n.clone(), c.clone());
            }
            if ok || spec.is_none() {
                self.scope.add_ctor(format!("{q}.{n}"), c.clone());
            }
        }
        for (n, ps) in &iface.pat_syns {
            let ok = pick(&cons, n);
            if !qualified && ok {
                self.scope.add_pat_syn(n.clone(), ps.clone());
            }
            if ok || spec.is_none() {
                self.scope.add_pat_syn(format!("{q}.{n}"), ps.clone());
            }
        }
        for (n, names) in &iface.bundled {
            let entry = self
                .bundled
                .entry(type_entity_id(&iface.types[n]))
                .or_default();
            for s in names {
                let module = if is_conname(s) {
                    iface.pat_syns.get(s).map(|p| p.module.clone())
                } else {
                    iface.values.get(s).map(|v| v.module.clone())
                };
                entry.extend(module.map(|m| (s.clone(), m)));
            }
        }
        for (n, t) in &iface.types {
            let ok = pick(&tys, n);
            if !qualified && ok {
                self.scope.add_type(n.clone(), t.clone());
            }
            if ok || spec.is_none() {
                self.scope.add_type(format!("{q}.{n}"), t.clone());
            }
        }
        Ok(())
    }

    /// Registers the module's types, constructors, classes, instances and top-level
    /// names.
    fn declare<'a>(&mut self, m: &ModSrc, decls: &[&'a CstNode]) -> R<DeclInfo<'a>> {
        check_no_default_sigs(decls)?;
        // Types first (names only), so that declarations can refer to each other.
        let mut datas = Vec::new();
        for td in decls {
            if let Some(dd) = td
                .child_rule("DataDecl")
                .or_else(|| td.child_rule("NewtypeDecl"))
            {
                let name = dd.child_rule("ConId").map(text).ok_or("bad data")?;
                let arity = dd.child_rules("TyParam").len();
                let ctors: Vec<String> = dd
                    .child_rules("ConDef")
                    .iter()
                    .filter_map(|cd| cd.child_rule("ConId").map(text))
                    .collect();
                self.own_ctors.extend(ctors.iter().cloned());
                let qual = format!("{}.{name}", self.module);
                let data = TypeEntity::Data {
                    qual: qual.clone(),
                    arity,
                    ctors,
                };
                self.scope.add_type(qual, data.clone());
                self.scope.add_type(name.clone(), data);
                datas.push(dd);
            } else if let Some(cd) = td.child_rule("ClassDecl") {
                let cb = cd.child_rule("ClassBody").ok_or("bad class")?;
                let name = cb.child_rule("ConId").map(text).ok_or("bad class")?;
                let qual = format!("{}.{name}", self.module);
                self.own_class_params
                    .insert(qual.clone(), cb.child_rules("TyParam").len());
                // Also under its qualified name, which tells it from an imported class.
                let class = TypeEntity::Class { qual: qual.clone() };
                self.scope.add_type(qual, class.clone());
                self.scope.add_type(name, class);
            }
        }
        self.declare_families(decls)?;
        self.check_deriving(decls)?;
        // Type synonyms, after the ones that they use (ADR 0230).
        for (name, tsd) in synonyms_in_order(&self.module, decls)? {
            let params: Vec<String> = tsd
                .child_rules("TyParam")
                .iter()
                .map(|p| p.child_rule("VarId").map(text).unwrap_or_default())
                .collect();
            let te = tsd.child_rule("TypeExpr").ok_or("bad type")?;
            let vars: BTreeMap<String, Ty> = params
                .iter()
                .enumerate()
                .map(|(i, p)| (p.clone(), Ty::Gen(i as u32)))
                .collect();
            let mut conv = TyConv {
                inf: self,
                depth: 0,
                marks: 0,
                wild: false,
                vars,
                allow_new: false,
                next: Box::new(|| tcon("?")),
            };
            let (params, rhs) = match conv.constraint_synonym(te, params.len())? {
                Some(constraints) => constraints,
                None => (params.len(), conv.type_expr(te)?.1),
            };
            drop(conv);
            let qual = format!("{}.{name}", self.module);
            let synonym = TypeEntity::Synonym {
                qual: qual.clone(),
                params,
                rhs,
            };
            self.scope.add_type(qual, synonym.clone());
            self.scope.add_type(name, synonym);
        }
        self.declare_family_instances(decls)?;
        // Constructors and fields.
        for dd in datas {
            self.declare_data(m, dd)?;
        }
        // Pattern synonyms (ADR 0136).
        self.declare_pat_syns(m, decls)?;
        for td in decls {
            if let Some(ra) = td.child_rule("RoleAnnotation") {
                self.declare_roles(ra)?;
            }
        }
        // Classes.
        let mut classes = Vec::new();
        for td in decls {
            if let Some(cd) = td.child_rule("ClassDecl") {
                let cb = cd.child_rule("ClassBody").ok_or("bad class")?;
                let name = self.declare_class(m, cb)?;
                classes.push((name, cb));
            }
        }
        self.check_superclass_cycles(classes.iter().map(|(name, _)| name.as_str()))?;
        self.find_dependent_classes();
        for (here, name, scheme) in std::mem::take(&mut self.unchecked_ctors) {
            self.check_unambiguous(here, &name, &scheme)?;
        }
        for (class, cb) in &classes {
            self.check_methods(class, cb)?;
        }
        // Top-level values.
        let g = group_decls(decls);
        self.top_bindings = g.funs.iter().map(|(n, _)| n.clone()).collect();
        for pb in &g.pats {
            pattern_binders(pb, &mut self.top_bindings);
        }
        for (n, cl) in &g.funs {
            let exported = is_exported(m.root, n);
            let sym = fn_symbol(m, n, exported);
            let arity = cl
                .first()
                .and_then(|fb| funbind_head(fb))
                .map_or(0, |h| h.1);
            self.own_top.insert(
                n.clone(),
                Arc::new(ValInfo {
                    name: n.clone(),
                    module: self.module.clone(),
                    scheme: Scheme::mono(tcon("()")),
                    kind: ValKind::Fn { sym, arity },
                }),
            );
        }
        for pb in &g.pats {
            let mut names = BTreeSet::new();
            pattern_binders(pb, &mut names);
            for n in names {
                let exported = is_exported(m.root, &n);
                let sym = fn_symbol(m, &n, exported);
                self.own_top.insert(
                    n.clone(),
                    Arc::new(ValInfo {
                        name: n.clone(),
                        module: self.module.clone(),
                        scheme: Scheme::mono(tcon("()")),
                        kind: ValKind::Fn { sym, arity: 0 },
                    }),
                );
            }
        }
        for d in crate::ffi::import_decls(m.root)? {
            let scheme = self.sig_scheme(d.ty)?;
            self.foreign_types.insert(d.name.clone(), scheme.ty.clone());
            let kind = ValKind::Fn {
                sym: fn_symbol(m, &d.name, is_exported(m.root, &d.name)),
                arity: crate::ffi::arity(&scheme.ty),
            };
            self.own_top.insert(
                d.name.clone(),
                Arc::new(ValInfo {
                    name: d.name,
                    module: self.module.clone(),
                    scheme,
                    kind,
                }),
            );
        }
        for (n, te) in &g.sigs {
            let scheme = self.sig_scheme(te)?;
            if n.starts_with(crate::ffi::EXPORT_PREFIX) {
                self.foreign_types.insert(n.clone(), scheme.ty.clone());
            }
            let has_def = self.own_top.contains_key(n);
            if has_def {
                if let Some(v) = self.own_top.get_mut(n) {
                    Arc::make_mut(v).scheme = scheme;
                }
                continue;
            }
            if !m.is_lib || !n.starts_with("prim'") {
                return Err(format!(
                    "the type signature for '{n}' lacks an accompanying binding"
                ));
            }
            self.own_top.insert(
                n.clone(),
                Arc::new(ValInfo {
                    name: n.clone(),
                    module: self.module.clone(),
                    scheme,
                    kind: ValKind::Prim,
                }),
            );
        }
        // Instances.
        let mut instances = Vec::new();
        for td in decls {
            if let Some(id) = td.child_rule("InstanceDecl") {
                let ib = id.child_rule("InstBody").ok_or("bad instance")?;
                let idx = self.declare_instance(m, ib)?;
                instances.push((idx, ib));
            }
        }
        self.infer_contexts(&instances)?;
        Ok(DeclInfo { instances, classes })
    }

    fn declare_data(&mut self, _m: &ModSrc, dd: &CstNode) -> R<()> {
        let name = dd.child_rule("ConId").map(text).ok_or("bad data")?;
        let params: Vec<String> = dd
            .child_rules("TyParam")
            .iter()
            .map(|p| p.child_rule("VarId").map(text).unwrap_or_default())
            .collect();
        let qual = format!("{}.{name}", self.module);
        let res = tapps(
            Ty::Con(qual.clone()),
            (0..params.len() as u32).map(Ty::Gen).collect(),
        );
        let siblings: Vec<String> = dd
            .child_rules("ConDef")
            .iter()
            .filter_map(|cd| cd.child_rule("ConId").map(text))
            .collect();
        let strict_data = self.extensions.is_on("StrictData");
        let strict_by_default = strict_data && dd.kind == "DataDecl";
        let is_strict = |n: &CstNode| {
            if n.child_rule("LazyMark").is_none() {
                return Ok(strict_by_default || n.child_rule("StrictMark").is_some());
            }
            if strict_data {
                Ok(false)
            } else {
                Err(format!(
                    "a lazy field annotation (~) in the type '{name}' needs StrictData"
                ))
            }
        };
        let is_newtype = dd.kind == "NewtypeDecl";
        if is_newtype && siblings.len() != 1 {
            return Err(at_place(
                place(dd),
                &format!(
                    "the newtype '{name}' must have exactly one constructor, but it has {}",
                    siblings.len()
                ),
            ));
        }
        for cd in dd.child_rules("ConDef") {
            let cname = cd.child_rule("ConId").map(text).ok_or("bad constructor")?;
            let known = params.len() as u32;
            let result = cd.child_rule("GadtResult");
            let names = match result {
                Some(r) => {
                    let ta = r.child_rule("TypeApp").ok_or("bad constructor")?;
                    let mut vars = BTreeMap::new();
                    type_var_names(ta, &mut vars);
                    let shown = TyConv {
                        inf: self,
                        depth: 1,
                        marks: 0,
                        wild: false,
                        vars,
                        allow_new: false,
                        next: Box::new(|| tcon("_")),
                    }
                    .type_app(ta)?;
                    gadt_params(&name, &cname, params.len(), r, &shown.unqualified())?
                }
                None => params.clone(),
            };
            let mut vars: BTreeMap<String, Ty> =
                names.into_iter().zip((0..).map(Ty::Gen)).collect();
            let next = std::cell::Cell::new(known);
            let next_var = || {
                let v = next.get();
                next.set(v + 1);
                Ty::Gen(v)
            };
            for v in cd
                .child_rule("Forall")
                .map(|fa| fa.child_rules("TyParam"))
                .unwrap_or_default()
                .into_iter()
                .filter_map(|p| p.child_rule("VarId").map(text))
            {
                // In the `where` form, the result type may use the variable.
                if result.is_none() || !vars.contains_key(&v) {
                    vars.insert(v, next_var());
                }
            }
            let mut fields = Vec::new();
            let mut strict_fields = Vec::new();
            let mut args = Vec::new();
            let mut order: Vec<u32> = Vec::new();
            let preds;
            {
                let mut conv = TyConv {
                    inf: self,
                    depth: 1,
                    marks: 0,
                    wild: false,
                    vars,
                    allow_new: result.is_some() && cd.child_rule("Forall").is_none(),
                    next: Box::new(next_var),
                };
                preds = match cd.child_rule("Context") {
                    Some(c) => conv.context(c)?,
                    None => Vec::new(),
                };
                if let Some(p) = preds.iter().find(|p| p.class == EQUAL) {
                    return Err(format!(
                        "the equality '{}' of constructor {cname} refines its result type, which needs GADTs; GADTs is not supported (ADR 0183)",
                        display_pred(p)
                    ));
                }
                let fds = cd.child_rules("FieldDecl");
                if !fds.is_empty() {
                    for fd in fds {
                        let strict = is_strict(fd)?;
                        let te = fd.child_rule("TypeExpr").ok_or("bad field")?;
                        let (_, t) = conv.type_expr(te)?;
                        for v in fd.child_rules("VarId") {
                            fields.push(text(v));
                            strict_fields.push(strict);
                            args.push(t.clone());
                        }
                    }
                } else {
                    for at in cd.child_rules("ArgType") {
                        let strict = is_strict(at)?;
                        let atom = at
                            .child_rule("TypeAtom")
                            .ok_or("bad constructor argument")?;
                        strict_fields.push(strict);
                        args.push(conv.type_atom(atom)?);
                    }
                }
                if result.is_some() {
                    let gens =
                        written_type_vars(cd)
                            .into_iter()
                            .filter_map(|v| match conv.vars.get(&v) {
                                Some(Ty::Gen(i)) => Some(*i),
                                _ => None,
                            });
                    order = gens.collect();
                }
            }
            if !order.is_sorted() {
                let name = (self.module.clone(), cname.clone());
                self.own_ctor_type_args.insert(name, order);
            }
            let arity = args.len();
            if is_newtype {
                check_newtype_con(cd, &cname, arity)?;
            }
            let scheme = Scheme {
                ngen: next.get(),
                preds,
                equalities: Vec::new(),
                ty: funs(args.clone(), res.clone()),
            };
            if !scheme.preds.is_empty() || !self.families.is_empty() {
                self.unchecked_ctors
                    .push((place(cd), cname.clone(), scheme.clone()));
            }
            let ctor = Arc::new(CtorInfo {
                name: cname.clone(),
                module: self.module.clone(),
                type_name: qual.clone(),
                hidden_vars: next.get() - known,
                scheme,
                fields: fields.clone(),
                strict_fields,
                is_newtype,
                arity,
                is_infix: cd.child_rule(INFIX_CON).is_some(),
                siblings: siblings.clone(),
            });
            if ctor.is_newtype && ctor.is_existential() {
                return Err(at_place(
                    place(cd),
                    &format!(
                        "the constructor '{cname}' of a newtype cannot have type variables or a context of its own"
                    ),
                ));
            }
            for (i, (f, ft)) in fields.iter().zip(&args).enumerate() {
                if ctor.hides_field(i) {
                    continue;
                }
                let mut sel = Scheme {
                    ngen: params.len() as u32,
                    preds: Vec::new(),
                    equalities: Vec::new(),
                    ty: fun(res.clone(), ft.clone()),
                };
                // The variables of a quantified field are those of its selector.
                if let Ty::Forall(q) = ft {
                    let vars: Vec<Ty> = (sel.ngen..).take(q.nvars as usize).map(Ty::Gen).collect();
                    let (t, preds) = q.at(&vars);
                    sel = Scheme {
                        ngen: sel.ngen + q.nvars,
                        preds,
                        equalities: Vec::new(),
                        ty: fun(res.clone(), t),
                    };
                }
                self.own_top.insert(
                    f.clone(),
                    Arc::new(ValInfo {
                        name: f.clone(),
                        module: self.module.clone(),
                        scheme: sel,
                        kind: ValKind::Fn {
                            sym: String::new(),
                            arity: 1,
                        },
                    }),
                );
            }
            self.scope
                .add_ctor(format!("{}.{cname}", self.module), ctor.clone());
            self.scope.add_ctor(cname, ctor);
        }
        Ok(())
    }

    fn declare_pat_syns(&mut self, m: &ModSrc, decls: &[&CstNode]) -> R<()> {
        let mut sigs: BTreeMap<String, &CstNode> = BTreeMap::new();
        for td in decls {
            if let Some(psd) = td.child_rule("PatternSynDecl")
                && let Some(psa) = psd.child_rule("PatternSynAt")
                && let Some(te) = psa.child_rule("TypeExpr")
                && let Some(cid) = psa.child_rule("ConId").map(text)
            {
                sigs.insert(cid, te);
            }
        }
        for td in decls {
            let Some(psd) = td.child_rule("PatternSynDecl") else {
                continue;
            };
            let Some(psa) = psd.child_rule("PatternSynAt") else {
                continue;
            };
            if psa.child_rule("TypeExpr").is_some() {
                continue;
            }
            let name = psa
                .child_rule("ConId")
                .map(text)
                .ok_or("bad pattern synonym")?;
            let args_node = psa.child_rule("PatternSynArgs");
            let is_record = args_node.is_some_and(|a| {
                a.has_token("{") || a.children.iter().any(|c| !c.is_token && c.kind == "LBrace")
            });
            let params: Vec<String> = match args_node {
                Some(a) if is_record => a.child_rules("VarId").into_iter().map(text).collect(),
                Some(a) => a
                    .child_rules("SimpleExpr")
                    .into_iter()
                    .map(|se| {
                        se.child_rule("QName")
                            .map(name_of)
                            .ok_or_else(|| format!("bad pattern synonym parameter '{}'", text(se)))
                    })
                    .collect::<R<Vec<_>>>()?,
                None => Vec::new(),
            };
            let rhs = psa.child_rules("Expr");
            let pat_rhs = (*rhs.first().ok_or("bad pattern synonym RHS")?).clone();
            let wc = psa.child_rule("WhereClause");
            let builder = match wc.and_then(|w| w.child_rule("BlockAfter")) {
                Some(ba) => Some(pat_syn_builder(&name, params.len(), ba)?),
                // `crate::sugar` adds the right side as an expression.
                None => rhs
                    .get(1)
                    .map(|e| PatSynBuilder::Expr(params.clone(), (*e).clone())),
            };
            let bidirectional = psa.has_token("=") || builder.is_some();
            if !bidirectional && builder.is_none() && wc.is_some() {
                return Err(format!("bad where clause on pattern synonym '{name}'"));
            }
            let has_view = contains_view_pat(&pat_rhs);
            if bidirectional && builder.is_none() && has_view {
                return Err(format!(
                    "implicitly bidirectional pattern synonym '{name}' cannot contain a view pattern; use '<- ... where ...'"
                ));
            }
            let match_sym =
                derived_symbol(&self.module_sym, &format!("match_{}", symbol_part(&name)));
            let builder_sym =
                bidirectional.then(|| fn_symbol(m, &name, is_exported(m.root, &name)));
            let has_sig = sigs.contains_key(&name);
            let scheme = if let Some(te) = sigs.get(&name) {
                let scheme = self.sig_scheme(te)?;
                if !scheme.equalities.is_empty() {
                    return Err(format!(
                        "an equality in the type of the pattern synonym '{}' is not supported (ADR 0183)",
                        name
                    ));
                }
                scheme
            } else {
                let arg_tys: Vec<Ty> = params.iter().map(|_| self.fresh()).collect();
                let res_ty = self.fresh();
                Scheme::mono(funs(arg_tys, res_ty))
            };
            let info = PatSynInfo {
                name: name.clone(),
                module: self.module.clone(),
                params: params.clone(),
                is_record,
                match_sym: match_sym.clone(),
                builder_sym: builder_sym.clone(),
                pat_rhs: pat_rhs.clone(),
                builder: builder.clone(),
                bidirectional,
                scheme: scheme.clone(),
            };
            self.scope.add_pat_syn(name.clone(), info.clone());
            self.scope
                .add_pat_syn(format!("{}.{name}", self.module), info.clone());
            if let Some(sym) = &builder_sym {
                self.own_top.insert(
                    name.clone(),
                    Arc::new(ValInfo {
                        name: name.clone(),
                        module: self.module.clone(),
                        scheme: scheme.clone(),
                        kind: ValKind::Fn {
                            sym: sym.clone(),
                            arity: params.len(),
                        },
                    }),
                );
            }
            if is_record {
                let (arg_tys, res_ty) = split_fun(&scheme.ty, params.len());
                for (f, ft) in params.iter().zip(arg_tys) {
                    let sel_scheme = Scheme {
                        ngen: scheme.ngen,
                        preds: scheme.preds.clone(),
                        equalities: scheme.equalities.clone(),
                        ty: fun(res_ty.clone(), ft),
                    };
                    self.own_top.insert(
                        f.clone(),
                        Arc::new(ValInfo {
                            name: f.clone(),
                            module: self.module.clone(),
                            scheme: sel_scheme,
                            kind: ValKind::Fn {
                                sym: String::new(),
                                arity: 1,
                            },
                        }),
                    );
                }
            }
            self.pat_syn_decls.push(PatSynDecl {
                name,
                has_sig,
                params,
                is_record,
                match_sym,
                builder_sym,
                pat_rhs,
                builder,
                bidirectional,
                scheme,
            });
        }
        Ok(())
    }

    /// The type of the right side of a pattern synonym, unified with `ty`.
    fn pat_syn_rhs(&mut self, d: &PatSynDecl, ty: &Ty) -> R<()> {
        let name = &d.name;
        let (arg_tys, res_ty) = split_fun(ty, d.params.len());
        let opened = self.opened_patterns;
        let outer_types = self.scoped_tvars.clone();
        let rhs = self.patterns(|s| s.pat_expr(&d.pat_rhs));
        self.scoped_tvars = outer_types;
        let (rhs_ty, rhs_binds) = rhs?;
        check_pattern_vars(rhs_binds.iter().map(|(n, _)| n))?;
        if self.opened_patterns > opened {
            return Err(format!(
                "unsupported: pattern synonym '{name}' for a constructor with type variables or a context of its own"
            ));
        }
        self.unify_at(&res_ty, &rhs_ty, &format!("pattern synonym '{name}'"))?;
        for (p, at) in d.params.iter().zip(&arg_tys) {
            let (_, bt) = rhs_binds.iter().find(|(bn, _)| bn == p).ok_or_else(|| {
                format!("pattern synonym '{name}' parameter '{p}' is not bound in RHS")
            })?;
            let what = format!("parameter '{p}' of pattern synonym '{name}'");
            self.unify_at(at, bt, &what)?;
        }
        Ok(())
    }

    /// Infers a pattern synonym without a signature. The constraints of its pattern become
    /// parameters of the matcher and of the builder (ADR 0270).
    fn infer_pat_syn(&mut self, name: &str) -> R<()> {
        let Some(d) = self.pat_syn_decls.iter().find(|d| d.name == name).cloned() else {
            return Ok(());
        };
        let outer = self.level;
        self.level += 1;
        let args: Vec<Ty> = d.params.iter().map(|_| self.fresh()).collect();
        let res = self.fresh();
        let ty = funs(args, res);
        let start = self.evidence.len();
        let r = self.pat_syn_rhs(&d, &ty);
        self.level = outer;
        if r.is_err() {
            return self.first_failure(r);
        }
        let mut quant = Vec::new();
        self.zonk(&ty).vars(&mut quant);
        quant.retain(|v| self.levels[*v as usize] > outer && !self.rigid[*v as usize]);
        let mut params = Vec::new();
        self.solve(outer, &quant, &mut params, true)?;
        self.note_failures(start, &format!(" (in '{name}')"));
        self.first_failure(Ok(()))?;
        // A constraint on a type variable of the synonym that belongs to a restricted value. Only a
        // later use could solve it, and the matcher cannot take it as a parameter.
        let mut open = Vec::new();
        self.zonk(&ty).vars(&mut open);
        let blocked = self.wanted.iter().filter(|w| w.root >= start).find(|w| {
            let mut used = Vec::new();
            for t in &self.evidence[w.id].pred.args {
                self.zonk(t).vars(&mut used);
            }
            used.iter().any(|v| open.contains(v))
        });
        if let Some(w) = blocked {
            let p = display_pred(&self.zonk_pred(&self.evidence[w.id].pred));
            let e = format!("ambiguous type variable: cannot solve '{p}' (in '{name}')");
            return Err(at_place(w.place, &e));
        }
        // A parameter can have variables that the type does not have.
        for t in params.iter().flat_map(|(p, _)| &p.args) {
            self.zonk(t).vars(&mut quant);
        }
        quant.retain(|v| {
            self.prune(&Ty::Var(*v)) == Ty::Var(*v)
                && self.levels[*v as usize] > outer
                && !self.rigid[*v as usize]
        });
        let (equal, params): (Vec<_>, Vec<_>) =
            params.into_iter().partition(|(p, _)| p.class == EQUAL);
        let of_scheme = |p: &Pred| p.map(|t| gen_over(&self.zonk(t), 0, &quant));
        let (_, equalities) = split_equalities(equal.iter().map(|(p, _)| of_scheme(p)).collect());
        let scheme = Scheme {
            ngen: quant.len() as u32,
            preds: params.iter().map(|(p, _)| of_scheme(p)).collect(),
            equalities,
            ty: gen_over(&self.zonk(&ty), 0, &quant),
        };
        let mut shown = scheme.clone();
        shown
            .preds
            .retain(|p| !self.is_defaulted_constraint(&scheme, p));
        self.check_unambiguous(place(&d.pat_rhs), name, &shown)?;
        let dicts = params.into_iter().map(|(_, n)| n).collect();
        self.binding_dicts.insert(name.to_owned(), dicts);
        self.publish_pat_syn(&d, &scheme);
        Ok(())
    }

    /// Checks the pattern synonyms with signatures, and then every explicit builder against the
    /// type of its pattern synonym.
    fn check_pat_syns(&mut self) -> R<()> {
        let decls = self.pat_syn_decls.clone();
        for d in decls.iter().filter(|d| d.has_sig) {
            let stem = crate::lower::clean_hs_sym(&d.name);
            let params: Vec<String> = (0..d.scheme.preds.len())
                .map(|i| format!("_dict_{stem}_{i}"))
                .collect();
            self.binding_dicts.insert(d.name.clone(), params.clone());
            self.check_sig_scoped(&d.name, &d.scheme, &params, &[], None, &|s, t| {
                s.pat_syn_rhs(d, t)
            })?;
            self.publish_pat_syn(d, &d.scheme);
        }
        for d in &decls {
            let Some(builder) = &d.builder else {
                continue;
            };
            let name = &d.name;
            let scheme = self
                .own_pat_syns
                .iter()
                .find(|p| p.name == *name)
                .map(|p| p.scheme.clone())
                .ok_or("internal: a pattern synonym without a type")?;
            let dicts = self.binding_dicts.get(name).cloned().unwrap_or_default();
            self.check_sig_scoped(name, &scheme, &dicts, &[], None, &|s, t| match builder {
                PatSynBuilder::Expr(params, body) => {
                    let (arg_tys, res_ty) = split_fun(t, params.len());
                    let binds = params.iter().cloned().zip(arg_tys).collect();
                    let bt = s.with_scope(mono_binds(binds)?, |s| s.expr(body))?;
                    let what = format!("builder of pattern synonym '{name}'");
                    s.unify_at(&res_ty, &bt, &what)
                }
                PatSynBuilder::Clauses { clauses, .. } => {
                    s.clauses(&clauses.iter().collect::<Vec<_>>(), t)
                }
            })?;
        }
        Ok(())
    }

    fn publish_pat_syn(&mut self, d: &PatSynDecl, scheme: &Scheme) {
        let info = PatSynInfo {
            name: d.name.clone(),
            module: self.module.clone(),
            params: d.params.clone(),
            is_record: d.is_record,
            match_sym: d.match_sym.clone(),
            builder_sym: d.builder_sym.clone(),
            pat_rhs: d.pat_rhs.clone(),
            builder: d.builder.clone(),
            bidirectional: d.bidirectional,
            scheme: scheme.clone(),
        };
        self.scope.add_pat_syn(d.name.clone(), info.clone());
        self.scope
            .add_pat_syn(format!("{}.{}", self.module, d.name), info.clone());
        self.type_pat_syn_values(&info);
        self.own_pat_syns.push(info);
    }

    /// Gives the builder and the field selectors of a pattern synonym their types.
    fn type_pat_syn_values(&mut self, ps: &PatSynInfo) {
        if ps.builder_sym.is_some()
            && let Some(v) = self.own_top.get_mut(&ps.name)
        {
            Arc::make_mut(v).scheme = ps.scheme.clone();
        }
        if ps.is_record {
            let (args, res) = split_fun(&ps.scheme.ty, ps.params.len());
            for (f, ft) in ps.params.iter().zip(args) {
                if let Some(v) = self.own_top.get_mut(f) {
                    Arc::make_mut(v).scheme = Scheme {
                        ty: fun(res.clone(), ft),
                        ..ps.scheme.clone()
                    };
                }
            }
        }
    }

    /// Gives every top-level value its final type, which no longer refers to the type variables of
    /// this module (ADR 0267). A variable that is still open has no constraint, and no use fixes
    /// it, so the value has every type.
    fn close_top_types(&mut self) {
        let schemes: Vec<(String, Scheme)> = self
            .own_top
            .iter()
            .map(|(n, v)| (n.clone(), self.close_scheme(&v.scheme)))
            .collect();
        for (n, s) in schemes {
            if let Some(v) = self.own_top.get_mut(&n) {
                Arc::make_mut(v).scheme = s;
            }
        }
    }

    /// Gives every pattern synonym its final type, which no longer refers to the type variables of
    /// this module (ADR 0270).
    fn close_pat_syns(&mut self) {
        let mut synonyms = std::mem::take(&mut self.own_pat_syns);
        for ps in &mut synonyms {
            ps.scheme = self.close_scheme(&ps.scheme);
            self.type_pat_syn_values(ps);
            for name in [ps.name.clone(), format!("{}.{}", self.module, ps.name)] {
                self.scope.add_pat_syn(name, ps.clone());
            }
        }
        self.own_pat_syns = synonyms;
    }

    /// `crate::derive` makes the instances of the Prelude classes by their unqualified names.
    /// Here the names must be in scope and mean those classes.
    fn check_deriving(&self, decls: &[&CstNode]) -> R<()> {
        let anyclass = self.extensions.is_on("DeriveAnyClass");
        for ib in standalone_instances(decls).filter(|ib| {
            ib.child_rule(VIA_NEWTYPE).is_none() && ib.child_rule(VIA_ANYCLASS).is_none()
        }) {
            let class = ib.child_rule("QConId").ok_or("bad instance")?;
            let shown: Vec<String> = ib.child_rules("TypeAtom").into_iter().map(text).collect();
            self.check_derived_class(class, &shown.join(" "), false)
                .map_err(|e| at_place(place(ib), &e))?;
        }
        for td in decls {
            let Some(dd) = td
                .child_rule("DataDecl")
                .or_else(|| td.child_rule("NewtypeDecl"))
            else {
                continue;
            };
            let is_newtype = dd.kind == "NewtypeDecl";
            let classes = dd.child_rules("Deriving").into_iter().flat_map(|dv| {
                let strategy = dv.child_rule("DerivingStrategy").map(text);
                derived_classes(dv).into_iter().filter_map(move |(c, _)| {
                    let keep = !(is_newtype
                        && uses_newtype(base_of(&text(c)), strategy.as_deref(), anyclass));
                    let allow_anyclass = strategy.as_deref() != Some("stock")
                        && (strategy.as_deref() == Some("anyclass") || anyclass);
                    keep.then_some((c, allow_anyclass))
                })
            });
            for (c, allow_anyclass) in classes {
                let name = dd.child_rule("ConId").map(text).unwrap_or_default();
                self.check_derived_class(c, &name, allow_anyclass)?;
            }
        }
        Ok(())
    }

    /// The derived instance of `of` for the class that `c` names is one that `crate::derive` makes.
    fn check_derived_class(&self, c: &CstNode, of: &str, allow_anyclass: bool) -> R<()> {
        let raw = text(c);
        let class = self.lookup_class(&raw)?;
        if allow_anyclass
            || class == format!("Prelude.{}", base_of(&raw))
            || class == "GHC.Ix.Ix"
            || class == format!("{GENERICS}.Generic")
            || class == format!("{GENERICS}.Generic1")
            || class == "Data.Data.Data"
            || class == TYPEABLE
        {
            return Ok(());
        }
        Err(format!(
            "deriving {} for '{of}' is not supported (ADR 0049)",
            class_display(&class)
        ))
    }

    fn declare_class(&mut self, m: &ModSrc, cb: &CstNode) -> R<String> {
        let name = cb.child_rule("ConId").map(text).ok_or("bad class")?;
        let params: Vec<String> = cb
            .child_rules("TyParam")
            .iter()
            .filter_map(|p| p.child_rule("VarId").map(text))
            .collect();
        let nparams = params.len() as u32;
        let qual = format!("{}.{name}", self.module);
        let fundeps = fundeps::declared_fundeps(cb, class_display(&qual), &params)?;
        let class_vars: BTreeMap<String, Ty> =
            params.iter().cloned().zip((0..).map(Ty::Gen)).collect();
        let supers = match cb.child_rule("Context") {
            Some(ctx) => {
                let mut conv = TyConv {
                    inf: self,
                    depth: 0,
                    marks: 0,
                    wild: false,
                    vars: class_vars.clone(),
                    allow_new: false,
                    next: Box::new(|| tcon("?")),
                };
                conv.context(ctx)?
            }
            None => Vec::new(),
        };
        let (supers, equalities) = split_equalities(supers);
        self.check_equalities(cb, &equalities)?;
        let mut methods = Vec::new();
        let mut defaults: Vec<ClassDefault> = Vec::new();
        let mut signatures: Vec<(String, Place, Scheme)> = Vec::new();
        if let Some(ba) = cb.child_rule("BlockAfter") {
            for td in ba.child_rules("TopDecl") {
                if let Some(ts) = td.child_rule("TypeSig") {
                    let te = ts.child_rule("TypeExpr").ok_or("bad method")?;
                    let scheme = self.method_scheme(&class_vars, te)?;
                    for vn in ts.child_rules("VarName") {
                        methods.push((name_of(vn), scheme.clone()));
                    }
                } else if let Some(ds) = td.child_rule("DefaultSig") {
                    let vn = ds.child_rule("VarName").ok_or("bad default signature")?;
                    let te = ds.child_rule("TypeExpr").ok_or("bad default signature")?;
                    let scheme = self.method_scheme(&class_vars, te)?;
                    signatures.push((name_of(vn), place(vn), scheme));
                } else if let Some(fb) = td.child_rule("FunBind")
                    && let Some((mn, ar)) = funbind_head(fb)
                    && !defaults.iter().any(|d| d.method == mn)
                {
                    defaults.push(ClassDefault {
                        method: mn,
                        arity: ar,
                        signature: None,
                    });
                }
            }
        }
        for (i, (mn, here, _)) in signatures.iter().enumerate() {
            let e = if !methods.iter().any(|(n, _)| n == mn) {
                format!("'{mn}' is not a method of class '{}'", class_display(&qual))
            } else if signatures[i + 1..].iter().any(|(n, ..)| n == mn) {
                format!("duplicate default signature for '{mn}'")
            } else {
                continue;
            };
            return Err(at_place(*here, &e));
        }
        for (mn, here, scheme) in signatures {
            let same = methods
                .iter()
                .any(|(n, s)| *n == mn && same_method_type(nparams, &s.ty, &scheme.ty));
            if !same {
                let e =
                    format!("default signature of '{mn}' does not match the type of the method");
                return Err(at_place(here, &e));
            }
            let Some(d) = defaults.iter_mut().find(|d| d.method == mn) else {
                let e = format!("default signature of '{mn}' has no default definition");
                return Err(at_place(place(cb), &e));
            };
            d.signature = Some(scheme);
        }
        for (mn, s) in &methods {
            let mut preds = vec![Pred {
                class: qual.clone(),
                args: (0..nparams).map(Ty::Gen).collect(),
            }];
            preds.extend(s.preds.clone());
            let scheme = Scheme {
                ngen: s.ngen,
                preds,
                equalities: s.equalities.clone(),
                ty: s.ty.clone(),
            };
            self.own_top.insert(
                mn.clone(),
                Arc::new(ValInfo {
                    name: mn.clone(),
                    module: self.module.clone(),
                    scheme,
                    kind: ValKind::Method {
                        class: qual.clone(),
                    },
                }),
            );
        }
        self.has_class_equalities |= !equalities.is_empty();
        let required = methods
            .iter()
            .map(|(n, _)| n)
            .filter(|n| m.required.contains(*n))
            .cloned()
            .collect();
        self.new_classes.insert(
            qual.clone(),
            ClassInfo {
                name: qual.clone(),
                module: self.module.clone(),
                module_sym: m.sym.clone(),
                params: nparams,
                param_names: params,
                fundeps,
                supers,
                equalities,
                methods,
                defaults,
                required,
            },
        );
        Ok(qual)
    }

    /// The type `te` of a method of a class with the type variables `class_vars`.
    fn method_scheme(&self, class_vars: &BTreeMap<String, Ty>, te: &CstNode) -> R<Scheme> {
        let counter = std::cell::Cell::new(class_vars.len() as u32);
        let mut conv = TyConv {
            inf: self,
            depth: 0,
            marks: 0,
            wild: false,
            vars: class_vars.clone(),
            allow_new: true,
            next: Box::new(|| {
                let v = counter.get();
                counter.set(v + 1);
                Ty::Gen(v)
            }),
        };
        // The variables of a `forall` come first, in its order.
        for v in te.child_rule("Forall").map(forall_vars).unwrap_or_default() {
            let t = (conv.next)();
            conv.vars.insert(v, t);
        }
        let (preds, ty) = conv.type_expr(te)?;
        let (preds, equalities) = split_equalities(preds);
        self.check_equalities(te, &equalities)?;
        Ok(Scheme {
            ngen: counter.get(),
            preds,
            equalities,
            ty,
        })
    }

    /// The type variables of the methods of the class `class`, which is declared.
    fn check_methods(&self, class: &str, cb: &CstNode) -> R<()> {
        let Some(ba) = cb.child_rule("BlockAfter") else {
            return Ok(());
        };
        for td in ba.child_rules("TopDecl") {
            if let Some(vn) = td
                .child_rule("DefaultSig")
                .and_then(|ds| ds.child_rule("VarName"))
            {
                let name = name_of(vn);
                let ci = self.class_info(class)?;
                let signature = ci.default_of(&name).and_then(|d| d.signature.as_ref());
                let scheme = signature.ok_or("internal: no default signature")?;
                self.check_unambiguous(place(vn), &name, &with_class(ci, scheme))?;
            }
            let Some(ts) = td.child_rule("TypeSig") else {
                continue;
            };
            for vn in ts.child_rules("VarName") {
                let name = name_of(vn);
                self.check_unambiguous(place(ts), &name, &self.own_top[&name].scheme)?;
            }
        }
        Ok(())
    }

    /// Makes the instances of `Typeable` for the type constructors of this module (ADR 0190).
    /// The module of the class also makes the instance of an application, and those for the
    /// types of the modules before it.
    fn declare_typeable(&mut self, m: &ModSrc, decls: &[&CstNode]) {
        let mut types: BTreeSet<String> = decls
            .iter()
            .filter_map(|td| {
                td.child_rule("DataDecl")
                    .or_else(|| td.child_rule("NewtypeDecl"))
            })
            .filter_map(|dd| dd.child_rule("ConId"))
            .map(|c| format!("{}.{}", self.module, text(c)))
            .collect();
        if self.new_classes.contains_key(TYPEABLE) {
            let args = [Ty::Gen(0), Ty::Gen(1)];
            let context = args.iter().map(|t| Pred {
                class: TYPEABLE.to_owned(),
                args: vec![t.clone()],
            });
            let context = context.collect();
            self.push_typeable(m, "app", 2, tapp(Ty::Gen(0), Ty::Gen(1)), context);
            types.extend(["[]", "->", "()"].map(str::to_owned));
            types.extend((1..MAX_TYPEABLE_TUPLE).map(|n| format!("({})", ",".repeat(n))));
            for iface in self.prog.ifaces.values() {
                types.extend(iface.types.values().filter_map(|t| match t {
                    TypeEntity::Data { qual, .. } => Some(qual.clone()),
                    _ => None,
                }));
            }
        } else if !self.prog.classes.contains_key(TYPEABLE) {
            return;
        }
        // A `forall` below the top of a type is this type, which has no instance.
        types.remove("GHC.Exts.Any");
        for t in types {
            self.push_typeable(m, &t, 0, Ty::Con(t.clone()), Vec::new());
        }
    }

    fn push_typeable(&mut self, m: &ModSrc, name: &str, ngen: u32, head: Ty, context: Vec<Pred>) {
        let id = self.prog.instances.len() + self.new_instances.len();
        self.class_instances
            .entry(TYPEABLE.to_owned())
            .or_default()
            .push(id);
        self.new_instances.push(InstInfo {
            class: TYPEABLE.to_owned(),
            module: self.module.clone(),
            ngen,
            heads: vec![head],
            context,
            equalities: Vec::new(),
            overlap: Overlap::None,
            // `assign_class_symbols` makes it unique.
            sym: crate::lower::clean_hs_sym(&format!("{}__typeable_{name}", m.sym)),
            methods: Vec::new(),
            default_dicts: BTreeMap::new(),
            supers: Vec::new(),
            via: None,
        });
    }

    fn declare_instance(&mut self, m: &ModSrc, ib: &CstNode) -> R<usize> {
        let class_node = ib.child_rule("QConId").ok_or("bad instance")?;
        if let Some(ba) = ib.child_rule("BlockAfter") {
            check_no_default_sigs(&ba.child_rules("TopDecl"))?;
        }
        let class = self.lookup_class(&text(class_node))?;
        if kinds::KNOWN_CLASSES.contains(&class.as_str()) {
            return Err(at_place(
                place(class_node),
                &format!("the class '{class}' does not support user-specified instances"),
            ));
        }
        if class == TYPEABLE {
            return Err(at_place(
                place(class_node),
                "the class 'Typeable' does not support instances of the user",
            ));
        }
        check_instance_forall(ib).map_err(|e| at_place(place(class_node), &e))?;
        let atoms = ib.child_rules("TypeAtom");
        let counter = std::cell::Cell::new(0u32);
        let mut conv = TyConv {
            inf: self,
            depth: 0,
            marks: 0,
            wild: false,
            vars: BTreeMap::new(),
            allow_new: true,
            next: Box::new(|| {
                let v = counter.get();
                counter.set(v + 1);
                Ty::Gen(v)
            }),
        };
        let mut heads = atoms
            .iter()
            .map(|a| conv.type_atom(a))
            .collect::<R<Vec<_>>>()?;
        let context = ib
            .child_rule("Context")
            .or_else(|| ib.child_rule(DERIVED_CONTEXT));
        let mut context = match context {
            Some(c) => conv.context(c)?,
            None => Vec::new(),
        };
        drop(conv);
        let via = match ib.child_rule(VIA_NEWTYPE) {
            Some(_) => {
                let params = self.class_info(&class)?.params as usize;
                if heads.len() != params {
                    let what = format!("instance {}", display_constraint(&class, &heads));
                    self.check_class_args(class_node, &class, heads.len(), &what)?;
                }
                let derives_context = ib.child_rule(DERIVED_CONTEXT).is_some();
                let (own, inside) = self
                    .newtype_heads(&class, heads, derives_context)
                    .map_err(|e| at_place(place(class_node), &e))?;
                heads = own;
                if derives_context {
                    context.push(Pred {
                        class: class.clone(),
                        args: inside.clone(),
                    });
                    let supers = self.class_info(&class)?.supers.iter();
                    context.extend(
                        supers.map(|p| p.map(|t| t.map_gen(&|i| heads[i as usize].clone()))),
                    );
                }
                Some(ViaNewtype {
                    heads: inside,
                    dict: Dict::Param(String::new()),
                })
            }
            None => None,
        };
        let (context, equalities) = split_equalities(context);
        self.check_equalities(class_node, &equalities)?;
        self.check_no_family(&heads, "an instance")
            .map_err(|e| at_place(place(class_node), &e))?;
        let ngen = counter.get();
        self.check_class_args(
            class_node,
            &class,
            heads.len(),
            &format!("instance {}", display_constraint(&class, &heads)),
        )?;
        let head_name = heads
            .iter()
            .map(|h| {
                h.to_string()
                    .replace(['[', ']'], "List")
                    .replace(['(', ')', ',', ' ', '-', '>'], "_")
            })
            .collect::<Vec<_>>()
            .join("__");
        // `assign_class_symbols` makes it unique.
        let sym = crate::lower::clean_hs_sym(&format!("{}__inst_{class}_{head_name}", m.sym));
        let methods = ib
            .child_rule("BlockAfter")
            .map(|ba| {
                ba.child_rules("TopDecl")
                    .iter()
                    .filter_map(|td| td.child_rule("FunBind"))
                    .filter_map(|fb| funbind_head(fb).map(|(n, a)| (n, a, prim_alias(fb))))
                    .fold(
                        Vec::new(),
                        |mut acc: Vec<(String, usize, Option<String>)>, m| {
                            if !acc.iter().any(|x| x.0 == m.0) {
                                acc.push(m);
                            }
                            acc
                        },
                    )
            })
            .unwrap_or_default();
        let overlap = ib
            .child_rule("InstPragma")
            .and_then(|p| {
                Overlap::from_pragma(text(p).trim_matches(['{', '-', '#', '}'].as_slice()))
            })
            .unwrap_or_default();
        let duplicate = self.instances_of(&class).any(|i| {
            let i = self.instance(i);
            is_instance_of(&heads, &i.heads) && is_instance_of(&i.heads, &heads)
        });
        if duplicate {
            return Err(format!(
                "duplicate instance '{}'",
                display_constraint(&class, &heads)
            ));
        }
        let inst = InstInfo {
            class,
            module: self.module.clone(),
            ngen,
            heads,
            context,
            equalities,
            overlap,
            sym,
            methods,
            supers: Vec::new(),
            default_dicts: BTreeMap::new(),
            via,
        };
        let here = place(ib.child_rule("Context").unwrap_or(class_node));
        self.check_instance_fundeps(&inst, here)?;
        self.new_instances.push(inst);
        self.instance_places.push(here);
        let id = self.prog.instances.len() + self.new_instances.len() - 1;
        let class = self.instance(id).class.clone();
        self.class_instances.entry(class).or_default().push(id);
        Ok(id)
    }

    /// Superclass and `DefaultSignatures` constraints needed by an `anyclass`-derived instance.
    fn anyclass_context_preds(&mut self, id: usize, vars: &[Ty]) -> R<(Vec<Pred>, Vec<Pred>)> {
        let inst = self.instance(id);
        let ci = self.class_info(&inst.class)?.clone();
        let heads: Vec<Ty> = inst
            .heads
            .iter()
            .map(|h| h.map_gen(&|i| vars[i as usize].clone()))
            .collect();
        let mut fields: Vec<Pred> = ci
            .supers
            .iter()
            .map(|p| p.map(|t| t.map_gen(&|i| heads[i as usize].clone())))
            .collect();
        let mut assumed: Vec<Pred> = Vec::new();
        for d in &ci.defaults {
            let Some(signature) = &d.signature else {
                continue;
            };
            let (_, ms) = &ci.methods[ci.method_index(&d.method).ok_or("internal: no method")?];
            let mut method_vars = heads.clone();
            method_vars.extend((ci.params..ms.ngen).map(|_| self.fresh_rigid()));
            let (_, method_preds) = Self::instantiate_at(ms, &method_vars);
            let mut method_assumed = Vec::new();
            let mut todo = method_preds;
            while let Some(p) = todo.pop() {
                if method_assumed.contains(&p) {
                    continue;
                }
                for s in &self.class_info(&p.class)?.supers {
                    let s = s.map(|t| t.map_gen(&|i| p.args[i as usize].clone()));
                    todo.push(s);
                }
                method_assumed.push(p);
            }
            let mut names = BTreeMap::new();
            match_head(&signature.ty, &ms.ty, &mut names);
            let sig_vars: Vec<Ty> = (0..signature.ngen)
                .map(|i| match names.get(&i) {
                    _ if i < ci.params => heads[i as usize].clone(),
                    Some(t) => t.map_gen(&|g| method_vars[g as usize].clone()),
                    None => self.fresh_rigid(),
                })
                .collect();
            let (_, sig_preds) = Self::instantiate_at(signature, &sig_vars);
            for sp in sig_preds {
                if !method_assumed.contains(&sp) {
                    fields.push(sp);
                }
            }
            for ma in method_assumed {
                if !assumed.contains(&ma) {
                    assumed.push(ma);
                }
            }
        }
        Ok((fields, assumed))
    }

    /// Simplifies the contexts of the derived instances, which have a constraint for each field,
    /// to constraints on type variables. Instances that need each other start without a
    /// context, and grow until nothing changes (ADR 0221).
    fn infer_contexts(&mut self, instances: &[(usize, &CstNode)]) -> R<()> {
        let old = self.prog.instances.len();
        let mut derived = Vec::new();
        for (id, ib) in instances {
            if let Some(c) = ib.child_rule(DERIVED_CONTEXT) {
                let context = std::mem::take(&mut self.new_instances[*id - old].context);
                let vars: Vec<Ty> = (0..self.instance(*id).ngen)
                    .map(|_| self.fresh_rigid())
                    .collect();
                let (fields, assumed) = if ib.child_rule(VIA_ANYCLASS).is_some() {
                    self.anyclass_context_preds(*id, &vars)?
                } else {
                    let fields = context
                        .iter()
                        .map(|p| p.map(|t| t.map_gen(&|i| vars[i as usize].clone())))
                        .collect();
                    (fields, Vec::new())
                };
                let mut order = Vec::new();
                vars.iter().for_each(|v| v.vars(&mut order));
                derived.push((*id, c, fields, assumed, order));
            }
        }
        for _ in 0..100 {
            let mut changed = false;
            for (id, node, fields, assumed, order) in &derived {
                let mut context = Vec::new();
                for p in fields {
                    self.simplify(p, 0, &mut context).map_err(|e| {
                        at_place(place(node), &format!("{e} in a derived instance"))
                    })?;
                }
                context.retain(|p| !assumed.contains(p));
                let context = self.without_superclasses(context)?;
                let mut context: Vec<Pred> = context
                    .iter()
                    .map(|p| p.map(|t| gen_over(t, 0, order)))
                    .collect();
                context.sort_by_key(|p| p.args.iter().map(first_gen).min());
                let known = &mut self.new_instances[*id - old].context;
                if *known != context {
                    *known = context;
                    changed = true;
                }
            }
            if !changed {
                return Ok(());
            }
        }
        Err("the contexts of the derived instances never stop growing".to_owned())
    }

    /// The constraints of `context` that are not superclasses of others.
    fn without_superclasses(&self, context: Vec<Pred>) -> R<Vec<Pred>> {
        let mut implied: Vec<Pred> = Vec::new();
        for p in &context {
            let mut todo = vec![p.clone()];
            while let Some(p) = todo.pop() {
                for s in &self.class_info(&p.class)?.supers {
                    let s = s.map(|t| t.map_gen(&|i| p.args[i as usize].clone()));
                    if !implied.contains(&s) {
                        implied.push(s.clone());
                        todo.push(s);
                    }
                }
            }
        }
        Ok(context
            .into_iter()
            .filter(|p| !implied.contains(p))
            .collect())
    }

    /// Adds to `out` the constraints on type variables that `p` needs.
    fn simplify(&self, p: &Pred, depth: usize, out: &mut Vec<Pred>) -> R<()> {
        fn is_simple(t: &Ty) -> bool {
            match t {
                Ty::Var(_) => true,
                Ty::App(f, a) => is_simple(f) && is_simple(a),
                _ => false,
            }
        }
        let p = &self.zonk_pred(p);
        if p.class == EQUAL {
            if p.args.len() == 2 && p.args[0] == p.args[1] {
                return Ok(());
            }
            return Err(format!("could not deduce '{}'", display_pred(p)));
        }
        if p.args.iter().all(is_simple) {
            if !out.contains(p) {
                out.push(p.clone());
            }
            return Ok(());
        }
        // Each step can only add constraints, so a context that grows forever gets here.
        if depth > 100 || out.len() > 1000 {
            return Err(format!(
                "the constraint '{}' never gets simpler",
                display_pred(p)
            ));
        }
        match self.choose(p, false) {
            Choice::One(id, types) => {
                let inst = self.instance(id);
                let at = |i: u32| types.get(&i).cloned().unwrap_or(Ty::Gen(i));
                let side = |t: &Ty| self.zonk(&t.map_gen(&at));
                if inst.equalities.iter().any(|(a, b)| side(a) != side(b)) {
                    return Err(format!("no instance for '{}'", display_pred(p)));
                }
                inst.context
                    .iter()
                    .try_for_each(|c| self.simplify(&c.map(|t| t.map_gen(&at)), depth + 1, out))
            }
            _ => Err(format!("no instance for '{}'", display_pred(p))),
        }
    }

    fn check_bindings(&mut self, m: &ModSrc, decls: &[&CstNode], di: &DeclInfo) -> R<()> {
        // Record field selectors get their symbols.
        let field_names: Vec<String> = self
            .own_top
            .iter()
            .filter(|(_, v)| matches!(&v.kind, ValKind::Fn { sym, .. } if sym.is_empty()))
            .map(|(n, _)| n.clone())
            .collect();
        for f in field_names {
            let exported = is_exported(m.root, &f);
            let sym = fn_symbol(m, &f, exported);
            if let Some(v) = self.own_top.get_mut(&f) {
                Arc::make_mut(v).kind = ValKind::Fn { sym, arity: 1 };
            }
        }
        let binds: Vec<&CstNode> = decls
            .iter()
            .copied()
            .filter(|td| td.child_rule("TypeSig").is_some() || td.child_rule("FunBind").is_some())
            .collect();
        // Signatures of builtins in the base library have no binding: drop them here.
        let g = group_decls(&binds);
        let defined: BTreeSet<String> = g
            .funs
            .iter()
            .map(|(n, _)| n.clone())
            .chain(g.pats.iter().flat_map(|p| {
                let mut s = BTreeSet::new();
                pattern_binders(p, &mut s);
                s
            }))
            .collect();
        let binds: Vec<&CstNode> = binds
            .into_iter()
            .filter(|td| match td.child_rule("TypeSig") {
                Some(ts) => ts
                    .child_rules("VarName")
                    .iter()
                    .any(|v| defined.contains(&name_of(v))),
                None => true,
            })
            .collect();
        if let Some(fb) = decls
            .iter()
            .filter_map(|td| td.child_rule("FunBind"))
            .find(|fb| is_strict_binding(fb))
        {
            return Err(at_place(place(fb), "a top-level binding cannot be strict"));
        }
        self.default_decl(decls)?;
        self.binding_group(&binds, true)?;
        self.use_main(m, decls)?;
        self.check_pat_syns()?;
        // Class default methods.
        for (class, cb) in &di.classes {
            check_body(cb)?;
            if self.defers {
                continue;
            }
            let g = body_decls(cb);
            for (mn, cl) in &g.funs {
                self.check_default(class, cb, g.sigs.get(mn).copied(), mn, cl)?;
            }
        }
        // Instance methods.
        for (idx, ib) in &di.instances {
            check_body(ib)?;
            self.check_required_methods(*idx)?;
            self.check_superclasses(*idx, ib)?;
            if self.defers {
                continue;
            }
            let g = body_decls(ib);
            for (mn, cl) in &g.funs {
                self.check_instance_method(*idx, ib, g.sigs.get(mn).copied(), mn, cl)?;
            }
        }
        self.finish_constraints()?;
        self.specializations(decls, &di.instances)
    }

    /// The `main` that the module `Main` defines or exports has a type `IO t` (Haskell 2010,
    /// chapter 7). As in GHC, the program is a use of `main` at that type.
    fn use_main(&mut self, m: &ModSrc, decls: &[&CstNode]) -> R<()> {
        if self.module != "Main" {
            return Ok(());
        }
        let exported = self.exported_main(m.root)?;
        let own = || {
            decls
                .iter()
                .find_map(|td| main_binder(td))
                .map(|n| ("main".to_owned(), n))
        };
        let (name, node) = match exported {
            Some((name, node)) if !matches!(name.as_str(), "main" | "Main.main") => (name, node),
            other => match own().or(other) {
                Some(main) => main,
                None => return Ok(()),
            },
        };
        let t = self.var_occ_at(node, &name, node)?;
        self.main = Some(key(node));
        let io = tapp(tcon("Prelude.IO"), self.fresh());
        self.unify_at(&t, &io, "the type of 'main', which has to be 'IO t'")
            .map_err(|e| at_place(place(node), &e))
    }

    /// Decides what the inferred bodies left open.
    fn finish_constraints(&mut self) -> R<()> {
        // Remaining constraints at the top level are defaulted.
        let mut ps = Vec::new();
        self.solve_top(&mut ps)?;
        self.fix_local_groups();
        self.check_reductions()
    }

    /// The `default` declaration of the module.
    fn default_decl(&mut self, decls: &[&CstNode]) -> R<()> {
        let found: Vec<&CstNode> = decls
            .iter()
            .filter_map(|td| td.child_rule("DefaultDecl"))
            .collect();
        let [d] = found[..] else {
            return match found.len() {
                0 => Ok(()),
                _ => Err("multiple 'default' declarations".to_owned()),
            };
        };
        let mut classes = NUMERIC_CLASSES.to_vec();
        if self.extensions.is_on("OverloadedStrings") {
            classes.push("Data.String.IsString");
        }
        let mut types = Vec::new();
        for te in d.child_rules("TypeExpr") {
            let s = self.sig_scheme(te)?;
            let allowed = s.ngen == 0
                && s.preds.is_empty()
                && classes.iter().any(|c| {
                    matches!(
                        self.choose(&Pred::new(c, s.ty.clone()), false),
                        Choice::One(..)
                    )
                });
            if !allowed {
                return Err(format!(
                    "the default type '{}' is not an instance of 'Num'",
                    text(te).trim()
                ));
            }
            types.push(s.ty);
        }
        self.defaults = types;
        Ok(())
    }

    fn solve_top(&mut self, ps: &mut Vec<(Pred, String)>) -> R<()> {
        // Treat everything as ambiguous at level 0.
        for w in &mut self.wanted {
            w.level = 1;
        }
        let vars: Vec<u32> = (0..self.levels.len()).map(|v| v as u32).collect();
        for v in &vars {
            if self.levels[*v as usize] == 0 {
                self.levels[*v as usize] = 1;
            }
        }
        self.solve(0, &[], ps, false)?;
        self.first_failure(Ok(()))
    }

    /// Checks the default of the method `mn` with the signature `sig`, which has the equations
    /// `cl` in the class body `cb`.
    fn check_default(
        &mut self,
        class: &str,
        cb: &CstNode,
        sig: Option<&CstNode>,
        mn: &str,
        cl: &[&CstNode],
    ) -> R<()> {
        let ci = self.class_info(class)?.clone();
        let (_, ms) =
            ci.methods.iter().find(|(n, _)| n == mn).ok_or_else(|| {
                format!("'{mn}' is not a method of class '{}'", class_display(class))
            })?;
        // The variables of the class, and of the `forall` of the method, are in scope.
        let scoped = self.extensions.is_on("ScopedTypeVariables");
        let params = cb.child_rules("TyParam");
        let params = params.iter().filter_map(|p| p.child_rule("VarId"));
        let params = params.map(text).filter(|_| scoped);
        // The body has the default signature, if there is one, and its `forall`.
        let signature = ci.default_of(mn).and_then(|d| d.signature.as_ref());
        let ms = signature.unwrap_or(ms);
        let scheme = with_class(&ci, ms);
        let own = default_sig(cb, mn).and_then(|ds| ds.child_rule("TypeExpr"));
        let of_method = own.or(sig).and_then(|te| te.child_rule("Forall"));
        let of_method = of_method.map(forall_vars).unwrap_or_default();
        let vars: Vec<(String, Ty)> = params
            .zip((0..).map(Ty::Gen))
            .chain(of_method.into_iter().zip((ci.params..).map(Ty::Gen)))
            .collect();
        let mut dparams = vec!["_cls_dict".to_owned()];
        dparams.extend((0..ms.preds.len()).map(|i| format!("_mctx{i}")));
        self.check_sig_scoped(mn, &scheme, &dparams, &vars, None, &|st, t| {
            st.clauses(cl, t)
        })
    }

    /// The dictionaries that the default of `method` with the type `signature` takes in an
    /// instance.
    fn default_dicts(
        &mut self,
        at: &InstanceHead,
        method: &str,
        signature: &Scheme,
    ) -> R<Vec<Dict>> {
        let ci = at.class;
        let (_, ms) = &ci.methods[ci.method_index(method).ok_or("internal: no method")?];
        let outer = self.level;
        self.level += 1;
        let mut method_vars = at.heads.to_vec();
        method_vars.extend((ci.params..ms.ngen).map(|_| self.fresh_rigid()));
        let mut givens = vec![Given {
            pred: Pred {
                class: ci.name.clone(),
                args: at.heads.to_vec(),
            },
            dict: Dict::Param(OWN_DICT.to_owned()),
            last: true,
        }];
        givens.extend(at.givens.iter().cloned());
        let (_, method_preds) = Self::instantiate_at(ms, &method_vars);
        givens.extend(method_preds.into_iter().enumerate().map(|(i, pred)| Given {
            pred,
            dict: Dict::Param(format!("_mctx{i}")),
            last: false,
        }));
        let mut equalities = at.equalities.to_vec();
        equalities.extend(map_equalities(&ms.equalities, |t| {
            t.map_gen(&|g| method_vars[g as usize].clone())
        }));
        // The variables of the signature are those of the method under other names. One that
        // is only in the context is decided by the constraints.
        let mut names = BTreeMap::new();
        match_head(&signature.ty, &ms.ty, &mut names);
        let start = self.evidence.len();
        let ids: Vec<usize> = self.with_assumptions(&givens, &equalities, |s| {
            let vars: Vec<Ty> = (0..signature.ngen)
                .map(|i| match names.get(&i) {
                    _ if i < ci.params => at.heads[i as usize].clone(),
                    Some(t) => t.map_gen(&|g| method_vars[g as usize].clone()),
                    None => s.fresh(),
                })
                .collect();
            let sub = |t: &Ty| t.map_gen(&|g| vars[g as usize].clone());
            for (a, b) in map_equalities(&signature.equalities, sub) {
                s.want(at.node, equality(a, b));
            }
            let (_, preds) = Self::instantiate_at(signature, &vars);
            Ok(preds.into_iter().map(|p| s.want(at.node, p)).collect())
        })?;
        self.level = outer;
        self.solve(outer, &[], &mut Vec::new(), false)?;
        let note = format!(" (needed by the default definition of '{method}')");
        self.note_failures(start, &note);
        self.first_failure(Ok(()))?;
        ids.iter().map(|i| self.finalize(*i)).collect()
    }

    /// The instance `idx` defines the methods that have no default (`MIMOID_REQUIRED`).
    fn check_required_methods(&self, idx: usize) -> R<()> {
        let inst = self.instance(idx);
        if inst.via.is_some() {
            return Ok(());
        }
        let ci = self.class_info(&inst.class)?;
        if let Some(mn) = ci
            .required
            .iter()
            .find(|mn| inst.methods.iter().all(|(n, _, _)| n != *mn))
        {
            return Err(format!(
                "instance '{}' does not define '{mn}', which has no default definition",
                display_constraint(&inst.class, &inst.heads)
            ));
        }
        Ok(())
    }

    /// Finds the evidence for the superclasses of the instance `idx`, declared by `ib`.
    fn check_superclasses(&mut self, idx: usize, ib: &CstNode) -> R<()> {
        let inst = self.instance(idx).clone();
        let ci = self.class_info(&inst.class)?.clone();
        let params: Vec<String> = (0..inst.context.len())
            .map(|i| format!("_ctx{i}"))
            .collect();
        // Superclass evidence at the head, with the context as givens.
        let outer = self.level;
        self.level += 1;
        let skolems: Vec<Ty> = (0..inst.ngen).map(|_| self.fresh_rigid()).collect();
        let heads: Vec<Ty> = inst
            .heads
            .iter()
            .map(|h| h.map_gen(&|i| skolems[i as usize].clone()))
            .collect();
        let givens: Vec<Given> = inst
            .context
            .iter()
            .zip(&params)
            .map(|(p, d)| Given {
                pred: p.map(|t| t.map_gen(&|i| skolems[i as usize].clone())),
                dict: Dict::Param(d.clone()),
                last: false,
            })
            .collect();
        let head = ib
            .child_rule("Context")
            .or_else(|| ib.child_rule("QConId"))
            .ok_or("bad instance")?;
        let equalities = map_equalities(&inst.equalities, |t| {
            t.map_gen(&|i| skolems[i as usize].clone())
        });
        let super_ids: Vec<usize> = self.with_assumptions(&givens, &equalities, |s| {
            let at = |t: &Ty| t.map_gen(&|i| heads[i as usize].clone());
            for (a, b) in map_equalities(&ci.equalities, at) {
                s.want(head, equality(a, b));
            }
            let inside = inst.via.iter().map(|v| Pred {
                class: inst.class.clone(),
                args: v
                    .heads
                    .iter()
                    .map(|t| t.map_gen(&|i| skolems[i as usize].clone()))
                    .collect(),
            });
            Ok(ci
                .supers
                .iter()
                .map(|p| p.map(|t| t.map_gen(&|i| heads[i as usize].clone())))
                .chain(inside)
                .map(|p| s.want(head, p))
                .collect())
        })?;
        self.level = outer;
        let mut ps = Vec::new();
        self.solve(outer, &[], &mut ps, false)?;
        self.note_failures(
            0,
            &format!(
                " (superclass of instance '{}')",
                display_constraint(&inst.class, &inst.heads)
            ),
        );
        self.first_failure(Ok(()))?;
        let mut supers = super_ids
            .iter()
            .map(|i| self.finalize(*i))
            .collect::<R<Vec<_>>>()?;
        let inside = supers.split_off(ci.supers.len()).pop();
        if let Some(v) = &inst.via {
            let types = inst.heads.last().zip(v.heads.last());
            let (own, inside) = types.ok_or("internal: an instance without a type")?;
            self.check_newtype_methods(&ci, own, inside)
                .map_err(|e| at_place(place(head), &e))?;
        }
        let n = self.prog.instances.len();
        if idx >= n {
            let new = &mut self.new_instances[idx - n];
            new.supers = supers;
            if let (Some(v), Some(dict)) = (&mut new.via, inside) {
                v.dict = dict;
            }
            for d in &ci.defaults {
                if let Some(signature) = &d.signature
                    && inst.via.is_none()
                    && !inst.methods.iter().any(|(n, ..)| *n == d.method)
                {
                    let at = InstanceHead {
                        node: head,
                        class: &ci,
                        heads: &heads,
                        givens: &givens,
                        equalities: &equalities,
                    };
                    let dicts = self.default_dicts(&at, &d.method, signature)?;
                    let own = &mut self.new_instances[idx - n];
                    own.default_dicts.insert(d.method.clone(), dicts);
                }
            }
        }
        Ok(())
    }

    /// The type variables of the head of the instance `ib`, as in `declare_instance`.
    fn instance_vars_in_scope(&self, ib: &CstNode) -> R<BTreeMap<String, Ty>> {
        let counter = std::cell::Cell::new(0u32);
        let mut conv = TyConv {
            inf: self,
            depth: 0,
            marks: 0,
            wild: false,
            vars: BTreeMap::new(),
            allow_new: true,
            next: Box::new(|| {
                let v = counter.get();
                counter.set(v + 1);
                Ty::Gen(v)
            }),
        };
        for a in ib.child_rules("TypeAtom") {
            conv.type_atom(a)?;
        }
        Ok(conv.vars)
    }

    /// Checks that the signature `te` of the method `name` in an instance is as general as
    /// `scheme`, the type of the method at the head of the instance, whose first `ngen`
    /// variables are those of the head. Puts the variables of the `forall` in `vars`.
    fn instance_signature(
        &self,
        name: &str,
        te: &CstNode,
        scheme: &Scheme,
        ngen: u32,
        vars: &mut BTreeMap<String, Ty>,
    ) -> R<()> {
        // The variables of the signature, apart from those of the head.
        let counter = std::cell::Cell::new(ngen);
        let forall = te.child_rule("Forall").map(forall_vars).unwrap_or_default();
        let mut conv = TyConv {
            inf: self,
            depth: 0,
            marks: 0,
            wild: false,
            vars: vars.clone(),
            allow_new: true,
            next: Box::new(|| {
                let v = counter.get();
                counter.set(v + 1);
                Ty::Gen(v)
            }),
        };
        for v in &forall {
            let t = (conv.next)();
            conv.vars.insert(v.clone(), t);
        }
        let (_, ty) = conv.type_expr(te)?;
        let mut at: BTreeMap<u32, Ty> = (0..ngen).map(|i| (i, Ty::Gen(i))).collect();
        if !match_head(&self.zonk(&ty), &self.zonk(&scheme.ty), &mut at) {
            return Err(format!(
                "{}the signature of '{name}' in the instance is not as general as the type '{}' of the method",
                at_place(place(te), ""),
                display_ty(&scheme.ty)
            ));
        }
        for (i, v) in (ngen..).zip(forall) {
            if let Some(t) = at.remove(&i) {
                vars.insert(v, t);
            }
        }
        Ok(())
    }

    /// Checks the method `mn` of the instance `idx`, which has the equations `cl` and maybe the
    /// signature `sig` in the instance body `ib`.
    fn check_instance_method(
        &mut self,
        idx: usize,
        ib: &CstNode,
        sig: Option<&CstNode>,
        mn: &str,
        cl: &[&CstNode],
    ) -> R<()> {
        let inst = self.instance(idx).clone();
        let ci = self.class_info(&inst.class)?.clone();
        let params: Vec<String> = (0..inst.context.len())
            .map(|i| format!("_ctx{i}"))
            .collect();
        let (_, ms) = ci.methods.iter().find(|(n, _)| n == mn).ok_or_else(|| {
            format!(
                "'{mn}' is not a method of class '{}'",
                class_display(&inst.class)
            )
        })?;
        // forall inst vars, method vars. ctx, method_ctx => method type at the head.
        let shift = inst.ngen;
        let subst_gen = |i: u32| match inst.heads.get(i as usize) {
            Some(head) => head.clone(),
            None => Ty::Gen(i - ci.params + shift),
        };
        let mty = ms.ty.map_gen(&subst_gen);
        let mut preds = inst.context.clone();
        for p in &ms.preds {
            preds.push(p.map(|t| t.map_gen(&subst_gen)));
        }
        let mut all_params = params.clone();
        all_params.extend((0..ms.preds.len()).map(|i| format!("_mctx{i}")));
        let scheme = Scheme {
            ngen: shift + ms.ngen - ci.params,
            preds,
            equalities: inst
                .equalities
                .iter()
                .cloned()
                .chain(map_equalities(&ms.equalities, |t| t.map_gen(&subst_gen)))
                .collect(),
            ty: mty,
        };
        let what = format!("{}.{mn}", display_constraint(&inst.class, &inst.heads));
        // The method may use its own instance, whatever other instances there are.
        let own = Pred {
            class: inst.class.clone(),
            args: inst.heads.clone(),
        };
        let own_dict = Dict::Inst {
            inst: idx,
            args: params.iter().cloned().map(Dict::Param).collect(),
        };
        let mut vars = if self.extensions.is_on("ScopedTypeVariables") {
            self.instance_vars_in_scope(ib)?
        } else {
            BTreeMap::new()
        };
        if let Some(te) = sig {
            self.instance_signature(mn, te, &scheme, inst.ngen, &mut vars)?;
        }
        let vars: Vec<(String, Ty)> = vars.into_iter().collect();
        // The `default` of the module does not apply to a derived method.
        let class = ib.child_rule("QConId").map(text);
        let is_derived = ib.child_rule(STANDALONE).is_some()
            || class.is_some_and(|c| c.starts_with(crate::derive::P));
        let own_defaults =
            is_derived.then(|| std::mem::replace(&mut self.defaults, standard_defaults()));
        let checked = self.check_sig_scoped(
            &what,
            &scheme,
            &all_params,
            &vars,
            Some((&own, &own_dict)),
            &|st, t| st.clauses(cl, t),
        );
        if let Some(defaults) = own_defaults {
            self.defaults = defaults;
        }
        checked
    }

    /// What the lowering needs about the bodies that were inferred.
    fn finish_bodies(&mut self, info: &mut TypeInfo) -> R<()> {
        info.is_strict = self.extensions.is_on("Strict");
        info.quantified_args = std::mem::take(&mut self.quantified_args);
        for (k, name, module, res, ids, ty) in std::mem::take(&mut self.occ_raw) {
            let dicts = ids
                .iter()
                .filter(|i| !self.unpassed.contains(i))
                .map(|i| self.finalize(*i))
                .collect::<R<Vec<_>>>()
                .map_err(|e| format!("{e} for '{name}'"))?;
            info.occs.insert(
                k,
                Occ {
                    name,
                    module,
                    resolved: res,
                    dicts,
                    ty: self.zonk(&ty),
                },
            );
        }
        info.main = self.main.take().and_then(|k| info.occs.get(&k).cloned());
        for (k, entries) in std::mem::take(&mut self.wild_records_raw) {
            let mut resolved = Vec::with_capacity(entries.len());
            for (field, name, module, res, ids, ty) in entries {
                let dicts = ids
                    .iter()
                    .filter(|i| !self.unpassed.contains(i))
                    .map(|i| self.finalize(*i))
                    .collect::<R<Vec<_>>>()
                    .map_err(|e| format!("{e} for '{name}'"))?;
                resolved.push((
                    field,
                    Occ {
                        name,
                        module,
                        resolved: res,
                        dicts,
                        ty: self.zonk(&ty),
                    },
                ));
            }
            info.wild_records.insert(k, resolved);
        }
        for (k, id, _) in std::mem::take(&mut self.lit_raw) {
            let lt = self.lit_ty(self.finalize(id)?);
            info.lits.insert(k, lt);
        }
        info.fixities = std::mem::take(&mut self.op_fixities);
        for (k, id) in std::mem::take(&mut self.do_raw) {
            info.dos.insert(k, self.finalize(id)?);
        }
        for (k, id) in std::mem::take(&mut self.do_fail_raw) {
            info.do_fails.insert(k, self.finalize(id)?);
        }
        for (k, num, eq) in std::mem::take(&mut self.litpat_raw) {
            let lt = self.lit_ty(self.finalize(num)?);
            info.lit_pats.insert(k, (lt, self.finalize(eq)?));
        }
        for (k, is_string, eq) in std::mem::take(&mut self.strlitpat_raw) {
            info.str_lit_pats
                .insert(k, (self.finalize(is_string)?, self.finalize(eq)?));
        }
        for t in std::mem::take(&mut self.lazy_raw) {
            if let Some(name) = unlifted_name(&self.zonk(&t)) {
                return Err(format!(
                    "a lazy pattern cannot bind a variable of the unlifted type {name}"
                ));
            }
        }
        for (k, ts) in std::mem::take(&mut self.pat_bind_raw) {
            if ts.iter().any(|t| unlifted_name(&self.zonk(t)).is_some()) {
                info.unlifted_binds.insert(k);
            }
        }
        for (k, id) in std::mem::take(&mut self.enum_raw) {
            info.enums.insert(k, self.finalize(id)?);
        }
        for (k, t) in std::mem::take(&mut self.types_raw) {
            let z = self.zonk(&t);
            info.types.insert(k, z);
        }
        info.binding_dicts = std::mem::take(&mut self.binding_dicts);
        info.local_dicts = std::mem::take(&mut self.local_dicts);
        info.pattern_dicts = std::mem::take(&mut self.pattern_dicts);
        info.cases_lambdas = std::mem::take(&mut self.cases_lambdas);
        for (k, synonym, old, new) in std::mem::take(&mut self.synonym_updates_raw) {
            let finals = |ids: Vec<usize>| -> R<Vec<Dict>> {
                ids.into_iter().map(|i| self.finalize(i)).collect()
            };
            let match_dicts = finals(old).map_err(|e| format!("{e} in a record update"))?;
            let build_dicts = finals(new).map_err(|e| format!("{e} in a record update"))?;
            info.synonym_updates.insert(
                k,
                SynonymUpdate {
                    synonym,
                    match_dicts,
                    build_dicts,
                },
            );
        }
        for (k, updates) in std::mem::take(&mut self.record_updates_raw) {
            let updates = updates.into_iter().map(|(ctor, old_dicts, ids)| {
                Ok(CtorUpdate {
                    old_dicts,
                    new_dicts: ids
                        .into_iter()
                        .map(|i| self.finalize(i))
                        .collect::<R<_>>()
                        .map_err(|e| format!("{e} for an update of '{}'", ctor.name))?,
                    ctor,
                })
            });
            info.record_updates.insert(k, updates.collect::<R<_>>()?);
        }
        Ok(())
    }

    fn finish(&mut self) -> R<TypeInfo> {
        let mut info = TypeInfo {
            foreign: self.foreign_types.clone(),
            ..TypeInfo::default()
        };
        self.finish_bodies(&mut info)?;
        // The defaults have decided variables of the types of restricted bindings. Another
        // module cannot look them up.
        let mut own = std::mem::take(&mut self.own_top);
        for v in own.values_mut() {
            Arc::make_mut(v).scheme = self.zonk_scheme(&v.scheme);
        }
        self.own_top = own;
        let n = self.prog.instances.len();
        info.module_instances = (n..n + self.new_instances.len()).collect();
        info.fn_syms = self
            .own_top
            .values()
            .filter_map(|v| match &v.kind {
                ValKind::Fn { sym, .. } => Some(sym.clone()),
                _ => None,
            })
            .collect();
        info.pat_syns = self
            .own_pat_syns
            .iter()
            .map(|ps| {
                let mut p = ps.clone();
                p.scheme = self.zonk_scheme(&p.scheme);
                p
            })
            .collect();
        Ok(info)
    }

    /// What a literal with the `Num` (or `Fractional`) dictionary `d` becomes.
    fn lit_ty(&self, d: Dict) -> LitTy {
        let head_of = |d: &Dict| match d {
            Dict::Inst { inst, .. } => self.instance(*inst).head_con().map(str::to_owned),
            _ => None,
        };
        match head_of(&d).as_deref() {
            Some("Prelude.Ratio")
                if matches!(&d, Dict::Inst { args, .. }
                    if args.first().and_then(head_of).as_deref() == Some("Prelude.Integer")) =>
            {
                LitTy::Rational
            }
            Some("Prelude.Int") => LitTy::Int,
            Some("Prelude.Integer") => LitTy::Integer,
            Some("Prelude.Double") => LitTy::Double,
            Some("Prelude.Float") => LitTy::Float,
            other => other
                .and_then(FixedInt::from_type_name)
                .map_or(LitTy::Dict(d), LitTy::Fixed),
        }
    }

    fn type_all_subs(&self, t: &TypeEntity) -> Vec<String> {
        match t {
            TypeEntity::Data { ctors, qual, .. } => {
                let mut v = ctors.clone();
                for c in ctors {
                    if let Some(ci) = self
                        .scope
                        .ctors
                        .get(c)
                        .and_then(|cs| cs.iter().find(|ci| ci.type_name == *qual).cloned())
                    {
                        v.extend(ci.fields.clone());
                    }
                }
                v
            }
            TypeEntity::Class { qual } => self
                .class_info(qual)
                .map(|ci| ci.methods.iter().map(|(m, _)| m.clone()).collect())
                .unwrap_or_default(),
            TypeEntity::Synonym { .. } | TypeEntity::Family { .. } => Vec::new(),
        }
    }
}

/// An alternative of `\cases`.
pub(crate) struct CasesAlt<'a> {
    pub pats: Vec<&'a CstNode>,
    pub rhs: &'a CstNode,
    pub wc: Option<&'a CstNode>,
}

/// The alternatives of a `\cases` expression, or `None` for another `LamExpr`.
pub(crate) fn cases_alts(l: &CstNode) -> R<Option<Vec<CasesAlt<'_>>>> {
    let Some(blk) = l.child_rule("CasesBlock") else {
        return Ok(None);
    };
    let alts = blk
        .child_rules("CasesAlt")
        .into_iter()
        .map(|a| {
            let at = a.child_rule("CasesAltAt").ok_or("bad alternative")?;
            Ok(CasesAlt {
                pats: at.child_rules("SimpleExpr"),
                rhs: at
                    .child_rule("CaseRhs")
                    .or_else(|| at.child_rule("CasesRhs"))
                    .ok_or("bad alternative")?,
                wc: at.child_rule("WhereClause"),
            })
        })
        .collect::<R<Vec<_>>>()?;
    let first = alts.first().ok_or("\\cases needs an alternative")?;
    if alts.iter().any(|a| a.pats.len() != first.pats.len()) {
        return Err("\\cases alternatives have different numbers of arguments".to_owned());
    }
    Ok(Some(alts))
}

/// The guarded right-hand sides of an alternative.
pub(crate) fn guarded_alts(rhs: &CstNode) -> Vec<&CstNode> {
    let mut gs = rhs.child_rules("FirstGuardedRhs");
    gs.extend(rhs.child_rules("GuardedCaseRhs"));
    gs
}

fn contains_view_pat(n: &CstNode) -> bool {
    if !n.is_token && n.kind == "ViewPat" {
        return true;
    }
    n.children.iter().any(contains_view_pat)
}

/// The node that stands for the `main` that `td` binds: the clause, or the variable in a pattern.
pub(crate) fn main_binder(td: &CstNode) -> Option<&CstNode> {
    fn variable(n: &CstNode) -> Option<&CstNode> {
        let named = match n.kind.as_str() {
            "QName" => name_of(n) == "main",
            "VarId" => text(n) == "main",
            _ => false,
        };
        if named && !n.is_token {
            return Some(n);
        }
        n.children.iter().find_map(variable)
    }
    let fb = td.child_rule("FunBind")?;
    if let Some((name, _)) = funbind_head(fb) {
        return (name == "main").then_some(fb);
    }
    let mut names = BTreeSet::new();
    pattern_binders(fb, &mut names);
    let lhs = fb.child_rule("FunBindAt")?.child_rule("LhsExpr")?;
    names.contains("main").then(|| variable(lhs)).flatten()
}

/// Variables bound by a pattern binding's left-hand side.
pub(crate) fn pattern_binders(fb: &CstNode, out: &mut BTreeSet<String>) {
    visit_pattern_vars(fb, &mut |name, _| {
        out.insert(name);
    });
}

/// Calls `out` with each variable of a pattern binding's left-hand side and its place.
pub(crate) fn visit_pattern_vars<'a>(fb: &'a CstNode, out: &mut dyn FnMut(String, &'a CstNode)) {
    fn go<'a>(n: &'a CstNode, out: &mut dyn FnMut(String, &'a CstNode)) {
        if n.is_token {
            return;
        }
        match n.kind.as_str() {
            "QName" => {
                let s = name_of(n);
                if !is_conname(&s) {
                    out(s, n);
                }
            }
            "VarId" => out(text(n), n),
            "ViewPat" => {
                if let Ok((_, pat)) = view_parts(n) {
                    go(pat, out);
                }
            }
            "RecordBraces" => {
                for fb in n.child_rules("FieldBind") {
                    if let [e] = pat_items(fb)[..] {
                        go(e, out);
                    } else if let Some(qv) = fb.child_rule("QVarId") {
                        out(base_of(&text(qv)).to_owned(), qv);
                    }
                }
            }
            // The variables of a type annotation are type variables.
            "InfixOp" | "TypeExpr" => {}
            _ => {
                for c in &n.children {
                    go(c, out);
                }
            }
        }
    }
    if let Some(lhs) = fb
        .child_rule("FunBindAt")
        .and_then(|f| f.child_rule("LhsExpr"))
    {
        for c in rules(lhs) {
            if c.kind != "InfixOp" {
                go(c, out);
            }
        }
    }
}

/// The type of a character literal or a literal with a fraction that ends in `#`.
fn unboxed_lit_type(lit: &CstNode) -> Option<Ty> {
    if let Some(f) = lit.child_rule("FloatLit") {
        let raw = text(f);
        if raw.ends_with("##") {
            return Some(tcon("GHC.Exts.Double#"));
        }
        return raw.ends_with('#').then(|| tcon("GHC.Exts.Float#"));
    }
    let c = lit.child_rule("CharLit")?;
    text(c).ends_with('#').then(|| tcon("GHC.Exts.Char#"))
}

/// `m = prim'f`: the reserved builtin a method is defined as.
fn prim_alias(fb: &CstNode) -> Option<String> {
    let rhs = fb.child_rule("FunBindAt")?.child_rule("FunRhs")?;
    let e = rhs.child_rule("Expr")?;
    if e.child_rule("TypeExpr").is_some() {
        return None;
    }
    let oe = e.child_rule("OpExpr")?;
    let nts = oe.child_rules("NegTerm");
    if nts.len() != 1 || !op_nodes(oe).is_empty() {
        return None;
    }
    let ses = nts[0].child_rule("AppExpr")?.child_rules("SimpleExpr");
    if ses.len() != 1 {
        return None;
    }
    let n = name_of(ses[0].child_rule("QName")?);
    n.starts_with("prim'").then_some(n)
}

/// Whether the Prelude of the base library defines `name`, but that of GHC does not export it:
/// methods of `Floating` (ADR 0181), and `NonEmpty` for the method `sconcat` (ADR 0200).
pub(crate) fn is_hidden_in_prelude(name: &str) -> bool {
    matches!(
        name,
        "log1p"
            | "expm1"
            | "log1pexp"
            | "log1mexp"
            | "sconcat"
            | "NonEmpty"
            | ":|"
            | "ReadP"
            | "ReadPrec"
            | "readPrec"
            | "readListPrec"
            | "readP_to_S"
            | "readS_to_P"
            | "readPrec_to_S"
            | "readS_to_Prec"
    ) || name.starts_with("Prim'")
}

fn is_library(m: &str) -> bool {
    crate::program::BASE_LIBRARY.iter().any(|(n, _)| *n == m)
}

#[cfg(test)]
mod tests {
    use crate::program::{BASE_LIBRARY, analyze_program};
    use mimoid_lang_common::cli::SourceText;

    /// The values that `files` export and whose types have open variables.
    fn open_values(files: &[SourceText]) -> Vec<String> {
        let (prog, _) = analyze_program(files).unwrap_or_else(|e| panic!("{e}"));
        let mut open = Vec::new();
        for iface in prog.ifaces.values() {
            for (n, v) in &iface.values {
                let s = &v.scheme;
                let mut vars = Vec::new();
                s.ty.vars(&mut vars);
                s.preds
                    .iter()
                    .flat_map(|p| &p.args)
                    .for_each(|t| t.vars(&mut vars));
                if !vars.is_empty() {
                    open.push(format!("{}.{n}", iface.name));
                }
            }
        }
        open
    }

    #[test]
    fn adr0267_i1_interfaces_have_no_open_variables() {
        let imports: String = BASE_LIBRARY
            .iter()
            .map(|(name, _)| format!("import qualified {name}\n"))
            .collect();
        let library = SourceText::utf8("All.hs", format!("module All where\n{imports}"));
        assert_eq!(open_values(&[library]), Vec::<String>::new());

        let main = SourceText::utf8("Main.hs", "import B\nmain = print (length none)\n");
        for definitions in [
            "x = 1",
            "x = 1\nother = 2\nf n = n + x",
            "x = 10\nkeep a n = (a, n + x)",
            "(a, b) = (1, 2.5)",
            "(same, xs) = (\\v -> v, [])",
            "as = 1 : bs\nbs = 2 : as",
            "f = g\ng n = if n > 10 then n else f (n + 1)",
            "[p, q] = [1, 2]\nw@(h : _) = [4, 5]",
        ] {
            let b = SourceText::utf8(
                "B.hs",
                format!("module B where\nnone = []\n{definitions}\n"),
            );
            assert_eq!(open_values(&[main.clone(), b]), Vec::<String>::new());
        }
    }
}
