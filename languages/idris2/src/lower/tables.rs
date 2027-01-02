//! The type tables of an Idris 2 program (ADR 0057): declared types of functions and
//! constructors, `record`s, `interface`s and implementations, read from the declarations of
//! this file and, through the name tables (ADR 0052), of the imported modules.

use super::dependent::TypeFnClause;
use super::dpair::{dpair, forget_families};
use super::{
    LowerCtx, clean_idr_name, extract_clause_lhs, extract_str_lit, is_stdlib_module, number,
    split_qualified,
};
use mimoid_lang_common::names::{ExportedName, ModulePath, NameKind, qualified_symbol};
use mimoid_lang_common::peghs::{CstNode, unsupported_declaration};
use mimoid_lang_common::types::{Constraint, Instance, Interface, Literal, Quantity, Ty};
use std::collections::{BTreeMap, BTreeSet};

/// A declared type: constraints (`C a =>` and `{auto _ : C a}` at the front) and the rest.
/// Free type variables and leading implicit binders are the implicit arguments.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FnType {
    pub ty: Ty,
    pub constraints: Vec<Constraint>,
}

impl FnType {
    pub fn plain(ty: Ty) -> Self {
        Self {
            ty,
            constraints: Vec::new(),
        }
    }
}

/// Visibility and nature of one non-erased field of a `record`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RecordFieldMeta {
    pub implicit: bool,
    pub auto: bool,
}

/// A field of a `record` with the quantity 0, which has no value at run time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ErasedField {
    pub name: String,
    /// The number of the fields with a value before it, if it is an explicit argument of the
    /// constructor.
    pub before: Option<usize>,
}

/// A `record`: a single-constructor data type with one projection per field.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RecordInfo {
    pub name: String,
    pub params: Vec<String>,
    pub param_implicits: Vec<bool>,
    pub ctor_sym: String,
    pub tag: u32,
    pub fields: Vec<(String, Ty)>,
    pub field_metas: Vec<RecordFieldMeta>,
    pub erased_fields: Vec<ErasedField>,
    pub proj_syms: Vec<String>,
}

impl RecordInfo {
    pub fn ty(&self) -> Ty {
        Ty::apps(
            Ty::Con(self.name.clone()),
            self.params.iter().map(|p| Ty::var(p)).collect(),
        )
    }

    pub fn field_index(&self, f: &str) -> Option<usize> {
        self.fields.iter().position(|(n, _)| n == f)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum RecArg<'n> {
    Expr(&'n CstNode),
    Shorthand(&'n CstNode),
    Dict(&'n CstNode),
}

/// The arguments of the constructor of a record.
pub(super) struct CtorArgs<'n> {
    /// For each field with a value.
    pub slots: Vec<Option<RecArg<'n>>>,
    /// The arguments after those of the constructor.
    pub extra: Vec<&'n CstNode>,
    /// The arguments for the erased fields.
    pub erased: Vec<&'n CstNode>,
    /// The `before` of the explicit erased fields without an argument.
    pub missing: Vec<usize>,
}

impl RecordInfo {
    /// `map`, which gives the types for the parameters, with new ones for the erased fields that
    /// the types of the other fields mention.
    pub fn with_erased(
        &self,
        mut map: BTreeMap<String, Ty>,
        mut fresh: impl FnMut() -> Ty,
    ) -> BTreeMap<String, Ty> {
        for e in &self.erased_fields {
            map.insert(e.name.clone(), fresh());
        }
        map
    }
}

/// Align positional, named (`{ f = e }`, `{ f }`), and auto-dictionary (`@{ d }`) constructor
/// arguments against the fields of `r`.
pub(super) fn map_record_ctor_args<'n>(
    r: &RecordInfo,
    args: &[&'n CstNode],
) -> Result<CtorArgs<'n>, String> {
    let n = r.fields.len();
    let mut erased = Vec::new();
    let mut missing: Vec<&ErasedField> = r
        .erased_fields
        .iter()
        .filter(|e| e.before.is_some())
        .collect();
    let mut slots: Vec<Option<RecArg<'n>>> = vec![None; n];
    let mut extra: Vec<&'n CstNode> = Vec::new();
    for &arg in args {
        if let Some(ba) = arg.child_rule("BraceArgs") {
            let txt = ba.collect_text();
            if txt.trim_start().starts_with("@{") {
                if let Some(te) = ba.child_rule("TypeExpr")
                    && let Some(pos) = (0..n).find(|&i| slots[i].is_none() && r.field_metas[i].auto)
                {
                    slots[pos] = Some(RecArg::Dict(te));
                }
                continue;
            }
            for na in ba.child_rules("NamedArg") {
                let Some(sna) = na.child_rule("SimpleNamedArg") else {
                    continue;
                };
                let fname = clean_idr_name(sna);
                if let Some(i) = r.field_index(&fname) {
                    slots[i] = Some(match na.child_rule("TypeExpr") {
                        Some(te) => RecArg::Expr(te),
                        None => RecArg::Shorthand(sna),
                    });
                } else if r.erased_fields.iter().any(|e| e.name == fname)
                    || r.params.contains(&fname)
                {
                    missing.retain(|e| e.name != fname);
                    // Erased field or type parameter named at call/pattern site.
                } else {
                    return Err(format!(
                        "{}:{}: `{fname}` is not a field of `{}`",
                        sna.span.start.line, sna.span.start.column, r.name
                    ));
                }
            }
            continue;
        }
        if let Some(se) = arg.child_rule("SimpleExpr") {
            let pos = (0..n).find(|&i| slots[i].is_none() && !r.field_metas[i].implicit);
            if let Some(e) = missing.first()
                && e.before <= pos.or(Some(n))
            {
                missing.remove(0);
                erased.push(se);
            } else if let Some(pos) = pos {
                slots[pos] = Some(RecArg::Expr(se));
            } else {
                extra.push(se);
            }
        }
    }
    Ok(CtorArgs {
        slots,
        extra,
        erased,
        missing: missing.iter().filter_map(|e| e.before).collect(),
    })
}

/// An `interface` and the constructor of its dictionaries. `defaults[i]` is the symbol of
/// the default implementation of method `i`, which takes the dictionary first.
/// `determining` lists the positions of the determining parameters (`| a`, ADR 0062);
/// empty when the interface has none.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct IfaceInfo {
    pub iface: Interface,
    pub ctor_sym: String,
    pub tag: u32,
    pub defaults: Vec<Option<String>>,
    pub determining: Vec<usize>,
    pub method_implicits: Vec<Vec<super::implicits::ImplicitParam>>,
}

impl IfaceInfo {
    pub fn arity(&self) -> usize {
        self.iface.supers.len() + self.iface.methods.len()
    }
}

/// A `Type`-returning definition of one clause that a type can unfold once.
#[derive(Clone, Debug)]
pub(super) struct TypeDef {
    pub params: Vec<String>,
    pub body: Option<CstNode>,
    pub body_ty: Option<Ty>,
    pub ns: ModulePath,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DataCtorInfo {
    pub name: String,
    pub sym: String,
    pub tag: u32,
    pub arg_tys: Vec<Ty>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DataInfo {
    pub name: String,
    pub params: Vec<String>,
    /// Free type variables in a GADT kind header (leading implicit parameters).
    pub implicit_params: Vec<String>,
    pub ctors: Vec<DataCtorInfo>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DerivedImpl {
    pub symbol: String,
    pub target: String,
    pub iface: String,
    pub context: Vec<Constraint>,
}

pub(super) struct DeriveSpec {
    pub targets: Vec<String>,
    pub ifaces: Vec<String>,
}

const KNOWN_DERIVE_IFACES: &[&str] = &[
    "Eq",
    "Ord",
    "Show",
    "FromString",
    "Semigroup",
    "Monoid",
    "Generic",
    "Meta",
    "Hashable",
    "Pretty",
    "PrettyVal",
    "DecEq",
    "FromInteger",
    "DoubleLit",
    "IntegerLit",
    "StringLit",
    "CharLit",
];

/// Parse a top-level `%runElab` derivation (`derive`, `deriveIndexed`, `deriveMutual`,
/// `derivePattern`), returning `None` for any other `%runElab` macro.
pub(super) fn parse_run_elab_derive(red: &CstNode) -> Option<DeriveSpec> {
    let ae = red
        .child_rule("Expr")?
        .child_rule("OpExpr")?
        .child_rule("OpExprBase")
        .filter(|o| o.child_rule("OpTail").is_none())?
        .child_rule("AppExpr")?;
    let se = ae.child_rule("SimpleExpr")?;
    let head = simple_name(se).map(clean_idr_name)?;
    let last = head.rsplit('.').next().unwrap_or(&head);
    if !matches!(
        last,
        "derive" | "deriveIndexed" | "deriveMutual" | "derivePattern"
    ) {
        return None;
    }
    let args = ae.child_rules("ArgExpr");
    let first = args.first()?;
    let mut targets = Vec::new();
    for sl in first.find_all("StrLit") {
        if let Ok(s) = extract_str_lit(sl)
            && !s.is_empty()
        {
            targets.push(s);
        }
    }
    if targets.is_empty()
        && let Some(nm) = first.find_first("Name")
    {
        targets.push(clean_idr_name(nm));
    }
    if targets.is_empty() {
        return None;
    }
    let mut ifaces = Vec::new();
    if args.len() >= 2
        && let Some(last_list) = args
            .iter()
            .skip(1)
            .filter_map(|a| a.find_first("ListExpr"))
            .next_back()
    {
        for e in last_list.child_rules("Expr") {
            if let Some(nm) = e.find_first("Name") {
                ifaces.push(clean_idr_name(nm));
            }
        }
    }
    Some(DeriveSpec { targets, ifaces })
}

/// The operators in scope: `(precedence, right_assoc)` of the infix ones, and the precedence of
/// the prefix ones.
#[derive(Debug, Clone, Default)]
pub struct FixityMap {
    pub infix: BTreeMap<String, (u8, bool)>,
    pub prefix: BTreeMap<String, u8>,
}

impl FixityMap {
    fn insert(&mut self, is_infix: bool, op: String, fixity: (u8, bool)) {
        if is_infix {
            self.infix.insert(op, fixity);
        } else {
            self.prefix.insert(op, fixity.0);
        }
    }

    /// The fixity `text` that the hidden name `name` of a module holds.
    fn insert_hidden(&mut self, name: &str, text: &str) {
        for (tag, is_infix) in [(FIX_PREFIX, true), (PREFIX_PREFIX, false)] {
            if let Some(op) = name.strip_prefix(tag)
                && let Some((p, r)) = text.split_once(',')
                && let Ok(prec) = p.parse::<u8>()
            {
                self.insert(is_infix, op.to_owned(), (prec, r == "1"));
            }
        }
    }
}

/// A non-interface value context `(name : T) =>` of an implementation (ADR 0449).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ValueContextParam {
    pub name: Option<String>,
    pub ty: Ty,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Tables {
    /// Data and record types of this file: (namespace, name) -> qualified type name.
    pub types: BTreeMap<(ModulePath, String), String>,
    /// Interfaces of this file: (namespace, name) -> qualified interface name.
    pub iface_names: BTreeMap<(ModulePath, String), String>,
    /// Declared types of top-level functions, by symbol.
    pub fn_types: BTreeMap<String, FnType>,
    /// Types of constructors, by symbol.
    pub ctor_types: BTreeMap<String, FnType>,
    pub records: BTreeMap<String, RecordInfo>,
    /// Record constructor symbol -> qualified record type name.
    pub record_ctors: BTreeMap<String, String>,
    /// Field name -> the records that have it.
    pub fields: BTreeMap<String, Vec<String>>,
    pub ifaces: BTreeMap<String, IfaceInfo>,
    /// Method name -> (interface, method index).
    pub methods: BTreeMap<String, Vec<(String, usize)>>,
    pub instances: Vec<Instance>,
    /// Operator fixities `(precedence, right_assoc)`.
    pub fixities: FixityMap,
    /// Data definitions (ADTs and builtin ADTs) for `%runElab derive`.
    pub data_defs: BTreeMap<String, DataInfo>,
    /// Qualified names of builtin interfaces registered by `register_builtins`.
    pub builtin_ifaces: BTreeSet<String>,
    /// Derived implementations synthesized from `%runElab`, keyed by `RunElabDecl` start offset.
    pub derived_impls: BTreeMap<usize, Vec<DerivedImpl>>,
    /// `Type`-returning definitions of this file, by (namespace, name).
    pub type_defs: BTreeMap<(ModulePath, String), TypeDef>,
    /// Imported `Type`-returning definitions: (module, name) -> TypeDef.
    pub imported_type_defs: BTreeMap<(ModulePath, String), TypeDef>,
    /// Closed quantity-0 `List Type` constants of this file, by (namespace, name) (ADR 0457).
    pub type_list_defs: BTreeMap<(ModulePath, String), TypeDef>,
    /// Imported closed quantity-0 `List Type` constants: (module, name) -> TypeDef (ADR 0457).
    pub imported_type_list_defs: BTreeMap<(ModulePath, String), TypeDef>,
    /// Imported data and record types: (module, name) -> qualified type name.
    pub imported_types: BTreeMap<(ModulePath, String), String>,
    /// Imported interfaces: (module, name) -> qualified interface name.
    pub imported_ifaces: BTreeMap<(ModulePath, String), String>,
    /// The functions of this file that return a type by several clauses, by qualified name.
    pub type_fns: BTreeMap<String, Vec<TypeFnClause>>,
    /// The declared types that apply a function of `type_fns`, with the applications kept, by the
    /// symbol of the function they belong to.
    pub dependent_types: BTreeMap<String, Ty>,
    /// Whether reading a type keeps the applications of `type_fns`.
    pub keep_type_fns: bool,
    /// Non-interface value contexts `(x : T) =>` of implementations, by impl symbol (ADR 0449).
    pub impl_value_contexts: BTreeMap<String, Vec<ValueContextParam>>,
    /// Visible non-erased `%hint` function symbols (ADR 0449).
    pub hints: BTreeSet<String>,
    /// Functions declared with multiplicity `0` (ADR 0336).
    pub zero_fns: BTreeSet<String>,
    /// Eligible runtime implicit parameters of functions, by symbol (ADR 0336).
    pub fn_implicits: BTreeMap<String, Vec<super::implicits::ImplicitParam>>,
    /// Eligible runtime implicit parameters of data constructors, by symbol (ADR 0336).
    pub ctor_implicits: BTreeMap<String, Vec<super::implicits::ImplicitParam>>,
    /// Default types for `{default T x : K}` parameters of GADTs, by `(type_qname, param_name)` (ADR 0336).
    pub gadt_implicit_defaults: BTreeMap<(String, String), Ty>,
    /// Needed mask aligned with `fn_implicits`, by symbol (ADR 0336).
    pub fn_needed_implicits: BTreeMap<String, Vec<bool>>,
    /// Call/read summaries used to compute `fn_needed_implicits` across modules (ADR 0336).
    pub fn_implicit_analyses: BTreeMap<String, super::implicits::FnCallAnalysis>,
}

impl Tables {
    /// Gives the types of imported modules in imported signatures their qualified names. A module's
    /// interface is made before those of its imports are known, so it names their types as the
    /// source does.
    fn qualify_imported(&mut self) {
        let mut names: BTreeMap<&str, Option<&str>> = BTreeMap::new();
        for ((_, name), symbol) in &self.imported_types {
            names
                .entry(name)
                .and_modify(|s| *s = s.filter(|s| s == symbol))
                .or_insert(Some(symbol));
        }
        let signatures = self
            .ctor_types
            .values_mut()
            .chain(self.fn_types.values_mut());
        let fields = self.records.values_mut().flat_map(|r| &mut r.fields);
        let imp_tys = self
            .fn_implicits
            .values_mut()
            .chain(self.ctor_implicits.values_mut())
            .flat_map(|ps| ps.iter_mut().map(|p| &mut p.ty))
            .chain(self.gadt_implicit_defaults.values_mut());
        let iface_tys = self.ifaces.values_mut().flat_map(|i| {
            i.iface
                .methods
                .iter_mut()
                .map(|(_, ty)| ty)
                .chain(i.method_implicits.iter_mut().flatten().map(|p| &mut p.ty))
        });
        for ty in signatures
            .map(|f| &mut f.ty)
            .chain(fields.map(|(_, ty)| ty))
            .chain(imp_tys)
            .chain(iface_tys)
        {
            qualify(ty, &names);
        }
    }

    pub(super) fn passed_implicits(
        &self,
        sym: &str,
    ) -> Vec<(usize, super::implicits::ImplicitParam)> {
        let Some(imps) = self.fn_implicits.get(sym) else {
            return Vec::new();
        };
        let mask = self.fn_needed_implicits.get(sym);
        imps.iter()
            .enumerate()
            .filter(|(i, _)| mask.and_then(|m| m.get(*i).copied()).unwrap_or(false))
            .map(|(i, p)| (i, p.clone()))
            .collect()
    }

    pub fn interfaces(&self) -> BTreeMap<String, Interface> {
        self.ifaces
            .iter()
            .map(|(k, v)| (k.clone(), v.iface.clone()))
            .collect()
    }

    pub(super) fn lookup_type_def_by_canonical(&self, canonical: &str) -> Option<&TypeDef> {
        let key = canonical_key(canonical);
        self.type_defs
            .get(&key)
            .or_else(|| self.imported_type_defs.get(&key))
    }

    pub(super) fn lookup_type_list_def_by_canonical(&self, canonical: &str) -> Option<&TypeDef> {
        let key = canonical_key(canonical);
        self.type_list_defs
            .get(&key)
            .or_else(|| self.imported_type_list_defs.get(&key))
            .filter(|d| d.body_ty.is_some())
    }
}

fn canonical_key(canonical: &str) -> (ModulePath, String) {
    match split_qualified(canonical) {
        Some((ns, name)) => (ModulePath::from_dotted(ns), name.to_owned()),
        None => (ModulePath(Vec::new()), canonical.to_owned()),
    }
}

// Encoding of the tables in the name tables of a module (ADR 0052). The names start with
// `%`, which no Idris name does, so they never resolve a source reference.
const US: char = '\u{1f}';
const RS: char = '\u{1e}';
const GS: char = '\u{1d}';
const FS: char = '\u{1c}';
const S5: char = '\u{1b}';

pub(super) const TYPE_PREFIX: &str = "%ty:";
pub(super) const TYPEDEF_PREFIX: &str = "%tdef:";
pub(super) const TYPELIST_PREFIX: &str = "%tlist:";
/// Canonical symbol for standard `Prelude.id` from Idris 2 commit
/// `89ba32eb5eb325909bacd0d5411076ac28d166bb` (`libs/prelude/Prelude/Basics.idr`, lines 30-31,
/// sha256 `df02cf48425728d2377695d36508ae68afe25e245dcbfa2d93aeee8e8efa6827`; referenced by
/// `libs/base/Data/List/Quantifiers.idr`, lines 205-207,
/// sha256 `01bd35d4a7e899182e4e712745f606e5673c97608d13aa76d5ac49abde6bc9e5`).
pub(super) const PRELUDE_ID: &str = "Prelude.id";
const MAX_TYPE_LIST_DEPTH: usize = 64;
pub(super) const IFACE_PREFIX: &str = "%iface:";
pub(super) const FN_PREFIX: &str = "%fn:";
pub(super) const FN_IMP_PREFIX: &str = "%fimp:";
pub(super) const FN_IMP_ANA_PREFIX: &str = "%fana:";
pub(super) const FN_ZERO_PREFIX: &str = "%fzero:";
pub(super) const CTOR_PREFIX: &str = "%ctor:";
pub(super) const CTOR_IMP_PREFIX: &str = "%cimp:";
pub(super) const REC_PREFIX: &str = "%rec:";
pub(super) const IMPL_PREFIX: &str = "%impl:";
pub(super) const IMPL_VC_PREFIX: &str = "%ivc:";
pub(super) const HINT_PREFIX: &str = "%hint:";
const GADT_DEF_PREFIX: &str = "%gdef:";
pub(super) const FIX_PREFIX: &str = "%fix:";
/// The hidden names of the operators that are declared `prefix`.
const PREFIX_PREFIX: &str = "%prefix:";
pub(super) const DATA_PREFIX: &str = "%data:";

pub(super) type FixityEntry = (String, (u8, bool));

/// Parse a `FixDecl` (`infixl 5 comb`, ...), returning `(is_infix, [(op, (prec, right_assoc))])`.
pub(super) fn parse_fix_decl(fd: &CstNode) -> Option<(bool, Vec<FixityEntry>)> {
    let fix = fd.child_rule("Fix")?;
    let right = fix.has_token("infixr");
    let prec: u8 = fd
        .child_rule("IntLit")
        .and_then(|n| n.collect_text().trim().parse::<u8>().ok())
        .unwrap_or(9)
        .min(20);
    let mut ops = Vec::new();
    for iop in fd.child_rules("IOperator") {
        let mut op = iop.collect_text().trim().to_owned();
        if let Some(inner) = op.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
            op = inner.trim().to_owned();
        }
        ops.push((op, (prec, right)));
    }
    Some((!fix.has_token("prefix"), ops))
}

/// Precedence (`>= 1` for `fold_infix`) and right-associativity of an operator from
/// `fixities` and Idris 2's `Prelude/Ops.idr` + `Builtin.idr`.
pub(super) fn op_fixity(fixities: &FixityMap, op: &str) -> (u8, bool) {
    if let Some(&(prec, right)) = fixities.infix.get(op) {
        return (prec.saturating_add(1), right);
    }
    let (prec, right) = match op {
        "$" | "<|" => (0, true),
        "|>" | "<=>" => (0, false),
        ">>=" | "=<<" | ">>" | ">=>" | "<=<" | "<&>" => (1, false),
        "<|>" => (2, true),
        "<*>" | "*>" | "<*" => (3, false),
        "||" | "<$>" | "$>" | "<$" => (4, true),
        "&&" => (5, true),
        "==" | "/=" | "<" | "<=" | ">" | ">=" | "===" | "=" | "~=~" => (6, false),
        "<>>" => (6, true),
        "::" | "++" | "**" => (7, true),
        ":<" => (7, false),
        "+" | "-" | "<+>" => (8, false),
        "." | ".:" => (9, true),
        "*" | "/" | "div" | "`div`" | "mod" | "`mod`" => (9, false),
        _ => (9, false),
    };
    (prec + 1, right)
}

/// Interpret `ty` as an interface constraint `I a1 ... ak` when `I` is a known interface.
pub(super) fn ty_to_constraint(ty: &Ty, t: &Tables) -> Option<Constraint> {
    let mut args = Vec::new();
    let mut cur = ty;
    while let Ty::App(f, a) = cur {
        args.push((**a).clone());
        cur = f;
    }
    args.reverse();
    let Ty::Con(iface) = cur else {
        return None;
    };
    t.ifaces.contains_key(iface).then(|| Constraint {
        iface: iface.clone(),
        args,
    })
}

pub(super) fn record_ctor_fn_type(r: &RecordInfo, t: &Tables) -> FnType {
    let mut constraints = Vec::new();
    let mut ty = r.ty();
    for ((name, fty), meta) in r.fields.iter().zip(&r.field_metas).rev() {
        if meta.auto
            && let Some(c) = ty_to_constraint(fty, t)
        {
            constraints.push(c);
        }
        ty = Ty::Pi {
            name: Some(name.clone()),
            implicit: meta.implicit,
            quantity: Quantity::Many,
            dom: Box::new(fty.clone()),
            cod: Box::new(ty),
        };
    }
    constraints.reverse();
    FnType { ty, constraints }
}

fn enc_constraint(c: &Constraint) -> String {
    std::iter::once(c.iface.clone())
        .chain(c.args.iter().map(Ty::encode))
        .collect::<Vec<_>>()
        .join(&GS.to_string())
}

fn dec_constraint(s: &str) -> Option<Constraint> {
    let mut parts = s.split(GS);
    let iface = parts.next()?.to_owned();
    let args = parts.map(Ty::decode).collect::<Option<Vec<_>>>()?;
    Some(Constraint { iface, args })
}

fn enc_list(items: impl Iterator<Item = String>) -> String {
    items.collect::<Vec<_>>().join(&RS.to_string())
}

fn dec_list(s: &str) -> Vec<&str> {
    if s.is_empty() {
        Vec::new()
    } else {
        s.split(RS).collect()
    }
}

pub(super) fn enc_fn_type(f: &FnType) -> String {
    format!(
        "{}{US}{}",
        f.ty.encode(),
        enc_list(f.constraints.iter().map(enc_constraint))
    )
}

pub(super) fn dec_fn_type(s: &str) -> Option<FnType> {
    let (ty, cs) = s.split_once(US)?;
    Some(FnType {
        ty: Ty::decode(ty)?,
        constraints: dec_list(cs)
            .into_iter()
            .map(dec_constraint)
            .collect::<Option<Vec<_>>>()?,
    })
}

fn enc_hex(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn dec_hex(s: &str) -> Option<String> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let bytes = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

fn enc_implicit_param(p: &super::implicits::ImplicitParam) -> String {
    let kind = match &p.kind {
        super::implicits::ImplicitKind::Plain => "p".to_owned(),
        super::implicits::ImplicitKind::Auto => "a".to_owned(),
        super::implicits::ImplicitKind::Default(src) => format!("d{}", enc_hex(src)),
    };
    format!("{}{GS}{}{GS}{kind}", p.name, p.ty.encode())
}

fn dec_implicit_param(s: &str) -> Option<super::implicits::ImplicitParam> {
    let mut parts = s.splitn(3, GS);
    let name = parts.next()?.to_owned();
    let ty = Ty::decode(parts.next()?)?;
    let kind_s = parts.next()?;
    let kind = if kind_s == "p" {
        super::implicits::ImplicitKind::Plain
    } else if kind_s == "a" {
        super::implicits::ImplicitKind::Auto
    } else {
        let h = kind_s.strip_prefix('d')?;
        super::implicits::ImplicitKind::Default(dec_hex(h)?)
    };
    Some(super::implicits::ImplicitParam { name, ty, kind })
}

fn enc_fn_implicits(imps: &[super::implicits::ImplicitParam]) -> String {
    enc_list(imps.iter().map(enc_implicit_param))
}

fn dec_fn_implicits(s: &str) -> Option<Vec<super::implicits::ImplicitParam>> {
    dec_list(s).into_iter().map(dec_implicit_param).collect()
}

fn enc_usize_list(xs: &[usize], sep: char) -> String {
    xs.iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(&sep.to_string())
}

fn dec_usize_list(s: &str, sep: char) -> Option<Vec<usize>> {
    if s.is_empty() {
        return Some(Vec::new());
    }
    s.split(sep).map(|p| p.parse::<usize>().ok()).collect()
}

fn enc_call_edge(e: &super::implicits::ImplicitCallEdge) -> String {
    let exact = e.target_exact.as_deref().unwrap_or("");
    let qual = e
        .target_qual
        .as_ref()
        .map(ModulePath::dotted)
        .unwrap_or_default();
    let imps = e
        .target_imports
        .iter()
        .map(ModulePath::dotted)
        .collect::<Vec<_>>()
        .join(&FS.to_string());
    let named = e
        .named_deps
        .iter()
        .map(|(n, ds)| format!("{n}{S5}{}", enc_usize_list(ds, ',')))
        .collect::<Vec<_>>()
        .join(&FS.to_string());
    let raw_reads = e
        .raw_arg_reads
        .iter()
        .map(|(pos, ds)| format!("{pos}{S5}{}", enc_usize_list(ds, ',')))
        .collect::<Vec<_>>()
        .join(&FS.to_string());
    let arg_deps = e
        .arg_type_deps
        .iter()
        .map(|ds| enc_usize_list(ds, ','))
        .collect::<Vec<_>>()
        .join(&FS.to_string());
    let wilds = enc_usize_list(&e.wild_positions, ',');
    let ret = enc_usize_list(&e.return_deps, ',');
    [
        exact.to_owned(),
        qual,
        e.target_name.clone(),
        imps,
        named,
        raw_reads,
        arg_deps,
        wilds,
        ret,
    ]
    .join(&GS.to_string())
}

fn dec_call_edge(s: &str) -> Option<super::implicits::ImplicitCallEdge> {
    let parts: Vec<&str> = s.split(GS).collect();
    if parts.len() != 9 {
        return None;
    }
    let target_exact = (!parts[0].is_empty()).then(|| parts[0].to_owned());
    let target_qual = (!parts[1].is_empty()).then(|| ModulePath::from_dotted(parts[1]));
    let target_name = parts[2].to_owned();
    let target_imports = if parts[3].is_empty() {
        Vec::new()
    } else {
        parts[3].split(FS).map(ModulePath::from_dotted).collect()
    };
    let named_deps = if parts[4].is_empty() {
        Vec::new()
    } else {
        parts[4]
            .split(FS)
            .map(|entry| {
                let (n, ds) = entry.split_once(S5)?;
                Some((n.to_owned(), dec_usize_list(ds, ',')?))
            })
            .collect::<Option<Vec<_>>>()?
    };
    let raw_arg_reads = if parts[5].is_empty() {
        Vec::new()
    } else {
        parts[5]
            .split(FS)
            .map(|entry| {
                let (p, ds) = entry.split_once(S5)?;
                Some((p.parse::<usize>().ok()?, dec_usize_list(ds, ',')?))
            })
            .collect::<Option<Vec<_>>>()?
    };
    let arg_type_deps = if parts[6].is_empty() {
        Vec::new()
    } else {
        parts[6]
            .split(FS)
            .map(|ds| dec_usize_list(ds, ','))
            .collect::<Option<Vec<_>>>()?
    };
    let wild_positions = dec_usize_list(parts[7], ',')?;
    let return_deps = dec_usize_list(parts[8], ',')?;
    Some(super::implicits::ImplicitCallEdge {
        target_exact,
        target_qual,
        target_name,
        target_imports,
        named_deps,
        raw_arg_reads,
        arg_type_deps,
        wild_positions,
        return_deps,
    })
}

fn enc_fn_analysis(a: &super::implicits::FnCallAnalysis) -> String {
    let dir: String = a
        .direct
        .iter()
        .map(|b| if *b { '1' } else { '0' })
        .collect();
    format!("{dir}{US}{}", enc_list(a.calls.iter().map(enc_call_edge)))
}

fn dec_fn_analysis(s: &str) -> Option<super::implicits::FnCallAnalysis> {
    let (dir, calls_s) = s.split_once(US)?;
    let direct = dir.chars().map(|c| c == '1').collect();
    let calls = dec_list(calls_s)
        .into_iter()
        .map(dec_call_edge)
        .collect::<Option<Vec<_>>>()?;
    Some(super::implicits::FnCallAnalysis { direct, calls })
}

fn enc_typedef(d: &TypeDef) -> Option<String> {
    let ty = d.body_ty.as_ref()?;
    Some(format!(
        "{}{US}{}{US}{}",
        d.ns.dotted(),
        enc_list(d.params.iter().cloned()),
        ty.encode()
    ))
}

fn dec_typedef(s: &str) -> Option<TypeDef> {
    let p: Vec<&str> = s.split(US).collect();
    let [ns_s, params_s, ty_s] = p.as_slice() else {
        return None;
    };
    let ns = if ns_s.is_empty() {
        ModulePath(Vec::new())
    } else {
        ModulePath(ns_s.split('.').map(ToOwned::to_owned).collect())
    };
    Some(TypeDef {
        params: dec_list(params_s)
            .into_iter()
            .map(ToOwned::to_owned)
            .collect(),
        body: None,
        body_ty: Some(Ty::decode(ty_s)?),
        ns,
    })
}

fn enc_record(r: &RecordInfo) -> String {
    [
        r.name.clone(),
        enc_list(r.params.iter().cloned()),
        r.ctor_sym.clone(),
        r.tag.to_string(),
        enc_list(
            r.fields
                .iter()
                .zip(&r.proj_syms)
                .map(|((n, t), p)| format!("{n}{GS}{}{GS}{p}", t.encode())),
        ),
        enc_list(
            r.param_implicits
                .iter()
                .map(|b| if *b { "1" } else { "0" }.to_owned()),
        ),
        enc_list(r.field_metas.iter().map(|m| {
            match (m.implicit, m.auto) {
                (true, true) => "2",
                (true, false) => "1",
                _ => "0",
            }
            .to_owned()
        })),
        enc_list(r.erased_fields.iter().map(|e| {
            let before = e.before.map(|n| n.to_string()).unwrap_or_default();
            format!("{}{GS}{before}", e.name)
        })),
    ]
    .join(&US.to_string())
}

fn dec_record(s: &str) -> Option<RecordInfo> {
    let p: Vec<&str> = s.split(US).collect();
    let [name, params, ctor_sym, tag, fields, imps, metas, erased] = p.as_slice() else {
        return None;
    };
    let mut fs = Vec::new();
    let mut ps = Vec::new();
    for f in dec_list(fields) {
        let q: Vec<&str> = f.split(GS).collect();
        let [n, t, sym] = q.as_slice() else {
            return None;
        };
        fs.push(((*n).to_owned(), Ty::decode(t)?));
        ps.push((*sym).to_owned());
    }
    let param_list: Vec<String> = dec_list(params)
        .into_iter()
        .map(ToOwned::to_owned)
        .collect();
    let param_implicits: Vec<bool> = dec_list(imps).into_iter().map(|b| b == "1").collect();
    let field_metas: Vec<RecordFieldMeta> = dec_list(metas)
        .into_iter()
        .map(|m| match m {
            "2" => RecordFieldMeta {
                implicit: true,
                auto: true,
            },
            "1" => RecordFieldMeta {
                implicit: true,
                auto: false,
            },
            _ => RecordFieldMeta {
                implicit: false,
                auto: false,
            },
        })
        .collect();
    let erased_fields: Vec<ErasedField> = dec_list(erased)
        .into_iter()
        .map(|e| {
            let (name, before) = e.split_once(GS)?;
            Some(ErasedField {
                name: name.to_owned(),
                before: before.parse().ok(),
            })
        })
        .collect::<Option<_>>()?;
    Some(RecordInfo {
        name: (*name).to_owned(),
        param_implicits,
        params: param_list,
        ctor_sym: (*ctor_sym).to_owned(),
        tag: tag.parse().ok()?,
        fields: fs,
        field_metas,
        erased_fields,
        proj_syms: ps,
    })
}

fn enc_iface(i: &IfaceInfo) -> String {
    [
        i.iface.name.clone(),
        enc_list(i.iface.params.iter().cloned()),
        enc_list(i.iface.supers.iter().map(enc_constraint)),
        enc_list(i.iface.methods.iter().zip(&i.defaults).map(|((n, t), d)| {
            format!("{n}{GS}{}{GS}{}", t.encode(), d.clone().unwrap_or_default())
        })),
        i.ctor_sym.clone(),
        i.tag.to_string(),
        enc_list(i.determining.iter().map(ToString::to_string)),
        enc_list(
            i.method_implicits
                .iter()
                .map(|ms| enc_hex(&enc_fn_implicits(ms))),
        ),
    ]
    .join(&US.to_string())
}

fn dec_iface(s: &str) -> Option<IfaceInfo> {
    let p: Vec<&str> = s.split(US).collect();
    let [
        name,
        params,
        supers,
        methods,
        ctor_sym,
        tag,
        determining,
        method_imps,
    ] = p.as_slice()
    else {
        return None;
    };
    let mut ms = Vec::new();
    let mut ds = Vec::new();
    for m in dec_list(methods) {
        let q: Vec<&str> = m.split(GS).collect();
        let [n, t, d] = q.as_slice() else {
            return None;
        };
        ms.push(((*n).to_owned(), Ty::decode(t)?));
        ds.push((!d.is_empty()).then(|| (*d).to_owned()));
    }
    let method_implicits = dec_list(method_imps)
        .into_iter()
        .map(|h| dec_hex(h).and_then(|raw| dec_fn_implicits(&raw)))
        .collect::<Option<Vec<_>>>()?;
    Some(IfaceInfo {
        iface: Interface {
            name: (*name).to_owned(),
            params: dec_list(params)
                .into_iter()
                .map(ToOwned::to_owned)
                .collect(),
            supers: dec_list(supers)
                .into_iter()
                .map(dec_constraint)
                .collect::<Option<Vec<_>>>()?,
            methods: ms,
        },
        ctor_sym: (*ctor_sym).to_owned(),
        tag: tag.parse().ok()?,
        defaults: ds,
        determining: dec_list(determining)
            .into_iter()
            .map(|d| d.parse().ok())
            .collect::<Option<Vec<_>>>()?,
        method_implicits,
    })
}

fn enc_data(d: &DataInfo) -> String {
    [
        d.name.clone(),
        enc_list(d.params.iter().cloned()),
        enc_list(d.ctors.iter().map(|c| {
            let tys = c
                .arg_tys
                .iter()
                .map(Ty::encode)
                .collect::<Vec<_>>()
                .join(",");
            format!("{}{GS}{}{GS}{}{GS}{tys}", c.name, c.sym, c.tag)
        })),
        enc_list(d.implicit_params.iter().cloned()),
    ]
    .join(&US.to_string())
}

fn dec_data(s: &str) -> Option<DataInfo> {
    let p: Vec<&str> = s.split(US).collect();
    let [name, params, ctors, implicit_params] = p.as_slice() else {
        return None;
    };
    let mut cs = Vec::new();
    for c in dec_list(ctors) {
        let q: Vec<&str> = c.split(GS).collect();
        let [cname, sym, tag, tys_s] = q.as_slice() else {
            return None;
        };
        let arg_tys = if tys_s.is_empty() {
            Vec::new()
        } else {
            tys_s
                .split(',')
                .map(Ty::decode)
                .collect::<Option<Vec<_>>>()?
        };
        cs.push(DataCtorInfo {
            name: (*cname).to_owned(),
            sym: (*sym).to_owned(),
            tag: tag.parse().ok()?,
            arg_tys,
        });
    }
    Some(DataInfo {
        name: (*name).to_owned(),
        params: dec_list(params)
            .into_iter()
            .map(ToOwned::to_owned)
            .collect(),
        implicit_params: dec_list(implicit_params)
            .into_iter()
            .map(ToOwned::to_owned)
            .collect(),
        ctors: cs,
    })
}

fn enc_instance(i: &Instance) -> String {
    [
        i.iface.clone(),
        enc_list(i.head.iter().map(Ty::encode)),
        enc_list(i.context.iter().map(enc_constraint)),
        i.symbol.clone(),
        i.named.clone().unwrap_or_default(),
    ]
    .join(&US.to_string())
}

fn dec_instance(s: &str) -> Option<Instance> {
    let p: Vec<&str> = s.split(US).collect();
    let [iface, head, context, symbol, named] = p.as_slice() else {
        return None;
    };
    Some(Instance {
        iface: (*iface).to_owned(),
        head: dec_list(head)
            .into_iter()
            .map(Ty::decode)
            .collect::<Option<Vec<_>>>()?,
        context: dec_list(context)
            .into_iter()
            .map(dec_constraint)
            .collect::<Option<Vec<_>>>()?,
        symbol: (*symbol).to_owned(),
        named: (!named.is_empty()).then(|| (*named).to_owned()),
    })
}

fn enc_value_contexts(vcs: &[ValueContextParam]) -> String {
    enc_list(vcs.iter().map(|vc| {
        format!(
            "{}{GS}{}",
            vc.name.clone().unwrap_or_default(),
            vc.ty.encode()
        )
    }))
}

fn dec_value_contexts(s: &str) -> Option<Vec<ValueContextParam>> {
    dec_list(s)
        .into_iter()
        .map(|item| {
            let (name, ty_s) = item.split_once(GS)?;
            Some(ValueContextParam {
                name: (!name.is_empty()).then(|| name.to_owned()),
                ty: Ty::decode(ty_s)?,
            })
        })
        .collect()
}

fn hidden(name: String, symbol: String, public: bool) -> ExportedName {
    ExportedName {
        name,
        symbol,
        kind: NameKind::Value,
        public,
    }
}

/// Whether a declaration has `export` or `public export` among its visibility options.
pub(super) fn is_exported(decl: &CstNode) -> bool {
    decl.find_all("VisOption")
        .iter()
        .any(|v| v.has_token("export"))
}

fn has_hint_opt(lc: &CstNode) -> bool {
    lc.child_rules("VisOpt")
        .into_iter()
        .filter_map(|v| v.child_rule("FnDirectOpt"))
        .any(|o| {
            o.collect_text()
                .trim()
                .strip_prefix('%')
                .is_some_and(|w| w.trim() == "hint")
        })
}

fn is_public_data(decl: &CstNode) -> bool {
    decl.child_rule("DataVisOpt")
        .and_then(|v| v.child_rule("VisOption"))
        .is_some_and(|v| v.has_token("public"))
}

fn record_name(rd: &CstNode) -> Option<String> {
    rd.child_rule("RecordBody")?
        .child_rule("DataTypeName")
        .map(clean_idr_name)
}

pub(super) fn has_record_body(rd: &CstNode) -> bool {
    rd.child_rule("RecordBody")
        .is_some_and(|b| b.has_token("where"))
}

fn iface_body(id: &CstNode) -> Option<&CstNode> {
    id.child_rule("IfaceBody")
}

fn iface_decl_name(id: &CstNode) -> Option<String> {
    iface_body(id)?.child_rule("Name").map(clean_idr_name)
}

/// The symbol of the function an implementation lowers to.
pub(super) fn impl_symbol(ns: &ModulePath, index: usize, named: Option<&str>) -> String {
    match named {
        Some(n) => qualified_symbol(ns, &format!("__impl_{n}")),
        None => qualified_symbol(ns, &format!("__impl{index}")),
    }
}

/// The record's constructor: the `constructor` clause, else the hidden `__mk<R>`.
pub(super) fn record_ctor_name(rd: &CstNode, rname: &str) -> String {
    rd.find_first("RecordConstructor")
        .and_then(|rc| rc.child_rule("DataConstructorName"))
        .map(clean_idr_name)
        .unwrap_or_else(|| format!("__mk{rname}"))
}

pub(super) struct RawRecordField<'a> {
    pub name: String,
    pub implicit: bool,
    pub auto: bool,
    pub erased: bool,
    pub te: &'a CstNode,
}

/// Every field of a record, in declaration order (`a, b : T` is two fields).
pub(super) fn record_fields_meta(rd: &CstNode) -> Vec<RawRecordField<'_>> {
    let mut out = Vec::new();
    for fd in rd.find_all("FieldDecl") {
        let implicit = fd.child_rule("LBrace").is_some();
        let auto = implicit && fd.has_token("auto");
        let Some(fb) = fd.child_rule("FieldBody") else {
            continue;
        };
        let erased = fb
            .child_rule("Multiplicity")
            .is_some_and(|m| m.collect_text().trim() == "0");
        let Some(te) = fb.child_rule("TypeExpr") else {
            continue;
        };
        for n in fb.child_rules("Name") {
            out.push(RawRecordField {
                name: clean_idr_name(n),
                implicit,
                auto,
                erased,
                te,
            });
        }
    }
    out
}

/// The non-erased fields of a record, in order (`a, b : T` is two fields).
pub(super) fn record_fields(rd: &CstNode) -> Vec<(String, &CstNode)> {
    record_fields_meta(rd)
        .into_iter()
        .filter(|f| !f.erased)
        .map(|f| (f.name, f.te))
        .collect()
}

/// A record that the lowering does not support: missing `RecordBody`.
pub(super) fn unsupported_record(rd: &CstNode) -> bool {
    rd.child_rule("RecordBody").is_none()
}

/// An interface that the lowering does not support: one it cannot read. Determining
/// parameters (`| a`) are supported (ADR 0062).
pub(super) fn unsupported_iface(id: &CstNode) -> bool {
    iface_body(id).is_none()
}

/// The positions of the determining parameters (`| a, b`) among the parameters.
fn iface_determining(id: &CstNode, params: &[String]) -> Vec<usize> {
    let Some(body) = iface_body(id).filter(|b| b.has_token("|")) else {
        return Vec::new();
    };
    body.child_rules("Name")
        .into_iter()
        .skip(1)
        .filter_map(|n| {
            let n = clean_idr_name(n);
            params.iter().position(|p| *p == n)
        })
        .collect()
}

/// The method claims and default definitions of an interface body.
pub(super) fn iface_items(id: &CstNode) -> (Vec<(String, &CstNode)>, Vec<&CstNode>) {
    let mut claims = Vec::new();
    let mut defs = Vec::new();
    let Some(blk) = iface_body(id).and_then(|b| b.child_rule("BlockAfter")) else {
        return (claims, defs);
    };
    for td in blk.child_rules("TopDecl") {
        if let Some(lc) = td.child_rule("LocalClaim")
            && let Some(tyd) = lc.child_rule("TyDecls")
            && let Some(te) = tyd.child_rule("TypeExpr")
        {
            for n in tyd.child_rules("Name") {
                claims.push((clean_idr_name(n), te));
            }
        } else if let Some(def) = td.child_rule("Definition") {
            defs.push(def);
        }
    }
    (claims, defs)
}

/// The parameters of an interface: `a` or `(f : Type -> Type)`.
fn iface_params(id: &CstNode) -> Vec<String> {
    let Some(body) = iface_body(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for p in body.child_rules("IfaceParam") {
        if let Some(n) = p.child_rule("Name") {
            out.push(clean_idr_name(n));
        } else if let Some(b) = p.child_rule("BasicMultiBinder") {
            for u in b.child_rules("UserName") {
                out.push(u.collect_text().trim().to_owned());
            }
        }
    }
    out
}

/// The parts of an implementation header: `[name]`, context, interface name node, heads, `using` names.
pub(super) struct ImplHeader<'a> {
    pub named: Option<String>,
    pub context: Vec<&'a CstNode>,
    pub value_contexts: Vec<(Option<String>, &'a CstNode)>,
    pub iface: &'a CstNode,
    pub heads: Vec<&'a CstNode>,
    pub using_names: Vec<String>,
    pub body: Option<&'a CstNode>,
}

pub(super) enum ReadImpl {
    Instance(Instance, Vec<ValueContextParam>),
    Skipped,
    Malformed,
}

pub(super) fn impl_header(idecl: &CstNode) -> Option<ImplHeader<'_>> {
    let body = idecl.child_rule("ImplBody")?;
    let names = body.child_rules("Name");
    let (named, iface) = if body.child_rule("LBrack").is_some() {
        (Some(clean_idr_name(names.first()?)), *names.get(1)?)
    } else {
        (None, *names.first()?)
    };
    let mut context = Vec::new();
    let mut value_contexts = Vec::new();
    let mut cur = body.child_rule("Constraints");
    while let Some(c) = cur {
        if let Some(ae) = c.child_rule("AppExpr") {
            context.push(ae);
        } else if let (Some(nm), Some(te)) = (c.child_rule("Name"), c.child_rule("TypeExpr")) {
            value_contexts.push((Some(clean_idr_name(nm)), te));
        }
        cur = c.child_rule("Constraints");
    }
    let mut in_using = false;
    let mut using_names = Vec::new();
    for c in &body.children {
        let is_kw = |kw: &str| {
            (c.is_token && c.text == kw)
                || (!c.is_token && c.kind == "Kw" && c.collect_text().trim() == kw)
        };
        if is_kw("using") {
            in_using = true;
        } else if is_kw("where") {
            break;
        } else if in_using && !c.is_token && c.kind == "Name" {
            using_names.push(clean_idr_name(c));
        }
    }
    Some(ImplHeader {
        named,
        context,
        value_contexts,
        iface,
        heads: body.child_rules("SimpleExpr"),
        using_names,
        body: body.child_rule("BlockAfter"),
    })
}

/// The method definitions of an implementation, grouped by method name, in order.
pub(super) fn impl_defs<'a>(
    body: Option<&'a CstNode>,
    fixities: &FixityMap,
) -> Vec<(String, Vec<&'a CstNode>)> {
    let mut out: Vec<(String, Vec<&'a CstNode>)> = Vec::new();
    let Some(blk) = body else {
        return out;
    };
    for td in blk.child_rules("TopDecl") {
        if let Some(def) = td.child_rule("Definition")
            && let Some(lhs) = extract_clause_lhs(def, fixities)
        {
            match out.last_mut() {
                Some((h, g)) if *h == lhs.head => g.push(def),
                _ => out.push((lhs.head, vec![def])),
            }
        }
    }
    out
}

impl LowerCtx {
    /// Register the type names, interfaces, records and implementations that later
    /// declarations refer to, then read every declared type (ADR 0057). `strict` reports
    /// implementations of interfaces that are neither declared nor imported.
    pub(super) fn build_tables(
        &mut self,
        top_decls: &[(ModulePath, &CstNode)],
        strict: bool,
    ) -> Result<(), String> {
        let mut t = Tables {
            fixities: self.fixities.clone(),
            ..Default::default()
        };
        // Names first, so that declarations can refer to later ones.
        for (ns, td) in top_decls {
            if let Some(dd) = td.child_rule("DataDecl")
                && let Some(n) = dd
                    .child_rule("DataDeclBody")
                    .and_then(|b| b.child_rule("DataTypeName"))
            {
                let name = clean_idr_name(n);
                t.types
                    .insert((ns.clone(), name.clone()), qualified_name(ns, &name));
            } else if let Some(rd) = td.child_rule("RecordDecl")
                && let Some(name) = record_name(rd)
            {
                t.types
                    .insert((ns.clone(), name.clone()), qualified_name(ns, &name));
            } else if let Some(id) = td.child_rule("IfaceDecl")
                && let Some(name) = iface_decl_name(id)
            {
                t.iface_names
                    .insert((ns.clone(), name.clone()), qualified_name(ns, &name));
            }
        }
        self.import_tables(&mut t);
        t.qualify_imported();
        self.register_builtins(&mut t);
        // Type definitions and closed quantity-0 `List Type` candidates, so that declared types
        // can reference their canonical names before unfolding (ADR 0457).
        let mut type_list_claims: BTreeMap<(ModulePath, String), &CstNode> = BTreeMap::new();
        for (i, (ns, td)) in top_decls.iter().enumerate() {
            if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
                && let Some(te) = tyd.child_rule("TypeExpr")
            {
                if returns_type(te) {
                    for nm in tyd.child_rules("Name") {
                        let raw = clean_idr_name(nm);
                        let defs: Vec<&CstNode> = top_decls[i..]
                            .iter()
                            .filter(|(n2, _)| n2 == ns)
                            .filter_map(|(_, d)| d.child_rule("Definition"))
                            .filter(|d| {
                                extract_clause_lhs(d, &t.fixities).is_some_and(|l| l.head == raw)
                            })
                            .collect();
                        t.type_defs
                            .insert((ns.clone(), raw.clone()), type_def_of(&defs, ns));
                    }
                } else if super::erased::is_zero(lc) && looks_like_list_type(te) {
                    for nm in tyd.child_rules("Name") {
                        let raw = clean_idr_name(nm);
                        let defs: Vec<&CstNode> = top_decls[i..]
                            .iter()
                            .filter(|(n2, _)| n2 == ns)
                            .filter_map(|(_, d)| d.child_rule("Definition"))
                            .filter(|d| {
                                extract_clause_lhs(d, &t.fixities).is_some_and(|l| l.head == raw)
                            })
                            .collect();
                        let def = type_def_of(&defs, ns);
                        if def.params.is_empty() && def.body.is_some() {
                            type_list_claims.insert((ns.clone(), raw.clone()), te);
                            t.type_list_defs.insert((ns.clone(), raw), def);
                        }
                    }
                }
            }
        }
        let mut impl_index = 0usize;
        let mut local_imp_kinds: BTreeMap<String, Vec<(String, super::implicits::ImplicitKind)>> =
            BTreeMap::new();
        for (ns, td) in top_decls {
            self.cur_ns = ns.clone();
            if let Some(dd) = td.child_rule("DataDecl") {
                self.read_data_decl(ns, dd, &mut t);
            } else if let Some(rd) = td.child_rule("RecordDecl") {
                self.read_record_decl(ns, rd, &mut t);
            } else if let Some(id) = td.child_rule("IfaceDecl") {
                self.read_iface_decl(ns, id, &mut t);
            } else if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let kinds = super::implicits::read_implicit_kinds(tyd.child_rule("TypeExpr"));
                let fty = self.read_fn_type(tyd.child_rule("TypeExpr"), &t);
                let fty = self.block_fn_type(td, fty, &t);
                let is_zero_claim = super::erased::is_zero(lc);
                for nm in tyd.child_rules("Name") {
                    let sym = qualified_symbol(ns, &clean_idr_name(nm));
                    if has_hint_opt(lc) && !is_zero_claim {
                        t.hints.insert(sym.clone());
                    }
                    if is_zero_claim {
                        t.zero_fns.insert(sym.clone());
                    }
                    local_imp_kinds.insert(sym.clone(), kinds.clone());
                    t.fn_types.insert(sym, fty.clone());
                }
            }
        }
        let mut elab_idx = 0usize;
        for (ns, td) in top_decls {
            self.cur_ns = ns.clone();
            if let Some(idecl) = td.child_rule("ImplDecl") {
                let index = impl_index;
                impl_index += 1;
                match self.read_impl_decl(ns, idecl, index, &t) {
                    ReadImpl::Instance(inst, vcs) => {
                        if !vcs.is_empty() {
                            t.impl_value_contexts.insert(inst.symbol.clone(), vcs);
                        }
                        t.instances.push(inst);
                    }
                    ReadImpl::Skipped => {}
                    ReadImpl::Malformed if strict => return Err(unsupported_declaration(idecl)),
                    ReadImpl::Malformed => {}
                }
            } else if let Some(red) = td.child_rule("RunElabDecl") {
                let idx = elab_idx;
                elab_idx += 1;
                if !self.read_run_elab_derive(ns, red, idx, &mut t) && strict {
                    return Err(unsupported_declaration(red));
                }
            }
        }
        let td_keys: Vec<(ModulePath, String)> = t.type_defs.keys().cloned().collect();
        for k in td_keys {
            if let Some(def) = t.type_defs.get(&k).cloned()
                && def.body_ty.is_none()
                && let Some(body) = &def.body
            {
                let saved = std::mem::replace(&mut self.cur_ns, def.ns.clone());
                let bset: std::collections::BTreeSet<String> = def.params.iter().cloned().collect();
                let ty = self.read_node_bound(body, &t, 0, &bset);
                self.cur_ns = saved;
                if let Some(entry) = t.type_defs.get_mut(&k) {
                    entry.body_ty = Some(ty);
                }
            }
        }
        let tl_keys: Vec<(ModulePath, String)> = t.type_list_defs.keys().cloned().collect();
        for k in tl_keys {
            let valid = (|| {
                let def = t.type_list_defs.get(&k)?.clone();
                let claim_te = type_list_claims.get(&k)?;
                let body = def.body.as_ref()?;
                let saved = std::mem::replace(&mut self.cur_ns, def.ns.clone());
                let ok_claim = self.is_standard_list_type_claim(claim_te, &t);
                let list_ty = ok_claim
                    .then(|| self.read_closed_type_list(body, &t, 0))
                    .flatten();
                self.cur_ns = saved;
                list_ty
            })();
            match valid {
                Some(ty) => {
                    if let Some(entry) = t.type_list_defs.get_mut(&k) {
                        entry.body_ty = Some(ty);
                    }
                }
                None => {
                    t.type_list_defs.remove(&k);
                }
            }
        }
        self.read_type_fns(top_decls, &mut t);
        self.cur_ns = self.module_path.clone();
        // The written Pi spine may end in a type alias that denotes a function.
        // The first defining clause also fixes how many explicit arguments are lowered.
        let mut clause_arities = BTreeMap::new();
        for (module, declaration) in top_decls {
            if let Some(definition) = declaration.child_rule("Definition")
                && let Some(lhs) = extract_clause_lhs(definition, &t.fixities)
            {
                let arity = lhs.explicit_arity();
                clause_arities
                    .entry((module.clone(), lhs.head))
                    .or_insert(arity);
            }
        }
        for (key, (sym, arity, _)) in self.mod_fns.iter_mut() {
            let clause_arity = clause_arities.get(key).map_or(0, |clause| {
                let block_arity = self
                    .fn_blocks
                    .get(sym)
                    .into_iter()
                    .flatten()
                    .filter_map(|block| self.block_params.get(block))
                    .map(Vec::len)
                    .sum::<usize>();
                block_arity + clause
            });
            if let Some(f) = t.fn_types.get(sym.as_str())
                && let Some(mask) = super::classes::erasure_mask_of(&f.ty)
            {
                *arity = mask.len().max(clause_arity);
                let mut floats = Vec::new();
                let mut cur = &f.ty;
                while let Ty::Pi {
                    implicit, dom, cod, ..
                } = cur
                {
                    if !implicit {
                        floats.push(matches!(&**dom, Ty::Con(c) if c == "Double"));
                    }
                    cur = cod;
                }
                if let Some(sig) = self.fn_sigs.get_mut(key) {
                    sig.param_is_float = floats;
                }
            } else {
                *arity = (*arity).max(clause_arity);
            }
        }
        // Re-check float parameters after normalizing aliases whose bodies were computed above.
        for (key, (sym, _, _)) in self.mod_fns.iter() {
            if let Some(f) = t.fn_types.get(sym.as_str()) {
                let mut floats = Vec::new();
                let mut cur = super::check::normalize_ty(&t, &f.ty);
                while let Ty::Pi {
                    implicit, dom, cod, ..
                } = cur
                {
                    if !implicit {
                        let dom_norm = super::check::normalize_ty(&t, &dom);
                        floats.push(matches!(dom_norm, Ty::Con(c) if c == "Double"));
                    }
                    cur = super::check::normalize_ty(&t, &cod);
                }
                if !floats.is_empty()
                    && let Some(sig) = self.fn_sigs.get_mut(key)
                {
                    sig.param_is_float = floats;
                }
            }
        }
        for (sym, kinds) in local_imp_kinds {
            if let Some(f) = t.fn_types.get(&sym) {
                let imps = super::implicits::extract_fn_implicits(&f.ty, &kinds);
                t.fn_implicits.insert(sym, imps);
            }
        }
        let mut fn_groups: BTreeMap<(ModulePath, String), Vec<&CstNode>> = BTreeMap::new();
        for (ns, td) in top_decls {
            if let Some(def) = td.child_rule("Definition")
                && let Some(lhs) = extract_clause_lhs(def, &t.fixities)
            {
                fn_groups
                    .entry((ns.clone(), lhs.head))
                    .or_default()
                    .push(def);
            }
        }
        let local_syms = BTreeMap::new();
        for ((ns, head), (sym, _, _)) in &self.mod_fns {
            if t.fn_implicits.contains_key(sym)
                && let Some(clauses) = fn_groups.get(&(ns.clone(), head.clone()))
            {
                let a = super::implicits::analyze_fn_clauses(
                    &t,
                    &self.file_modules,
                    ns,
                    &self.imports,
                    sym,
                    clauses,
                    &local_syms,
                );
                t.fn_implicit_analyses.insert(sym.clone(), a);
            }
        }
        let analyses = t.fn_implicit_analyses.clone();
        let env_opt = (!self.names.modules.is_empty()).then_some(&*self.names);
        super::implicits::solve_needed_implicits(&mut t, &analyses, env_opt);
        for (sym, _, arity) in self.known_ctors.values() {
            if !t.record_ctors.contains_key(sym)
                && let Some(imps) = t.ctor_implicits.get(sym)
                && !imps.is_empty()
            {
                self.ctors.get_or_register(sym, *arity + imps.len());
            }
        }
        self.tables = std::rc::Rc::new(t);
        Ok(())
    }

    /// Every imported module (and its nested submodules) in scope, excluding this file's modules.
    pub(super) fn imported_modules(&self) -> Vec<ModulePath> {
        let mut modules: Vec<ModulePath> = self.imports.unqualified.clone();
        for m in self.imports.qualifiers.values() {
            if !modules.contains(m) {
                modules.push(m.clone());
            }
        }
        let mut extra = Vec::new();
        for m in &modules {
            for p in self.names.modules.keys() {
                if p.0.starts_with(&m.0) && p != m && !modules.contains(p) {
                    extra.push(p.clone());
                }
            }
        }
        modules.extend(extra);
        modules.retain(|m| !self.file_modules.contains(m));
        modules
    }

    /// Collect imported and local `FixDecl` operator fixities before clause extraction.
    pub(super) fn register_fixities(&mut self, top_decls: &[(ModulePath, &CstNode)]) {
        self.fixities = FixityMap::default();
        for m in self.imported_modules() {
            let Some(names) = self.names.names(&m) else {
                continue;
            };
            for n in names.iter().filter(|n| n.public) {
                self.fixities.insert_hidden(&n.name, &n.symbol);
            }
        }
        for (_, td) in top_decls {
            if let Some(fd) = td.child_rule("FixDecl")
                && let Some((is_infix, ops)) = parse_fix_decl(fd)
            {
                for (op, fix) in ops {
                    self.fixities.insert(is_infix, op, fix);
                }
            }
        }
        // `Syntax.WithProof` and `Syntax.PreorderReasoning.Ops` of the standard library, as in
        // `op_fixity`.
        for (op, prec) in [("@@", 10), ("|~", 1)] {
            if !self.fixities.infix.contains_key(op) {
                self.fixities.prefix.entry(op.to_owned()).or_insert(prec);
            }
        }
    }

    /// The tables that the imported modules carry in their name tables.
    fn import_tables(&self, t: &mut Tables) {
        for m in &self.imported_modules() {
            let Some(names) = self.names.names(m) else {
                continue;
            };
            for n in names.iter().filter(|n| n.public) {
                let sym = n.symbol.as_str();
                if let Some(name) = n.name.strip_prefix(TYPE_PREFIX) {
                    t.imported_types
                        .insert((m.clone(), name.to_owned()), sym.to_owned());
                } else if let Some(name) = n.name.strip_prefix(TYPEDEF_PREFIX) {
                    if let Some(def) = dec_typedef(sym) {
                        t.imported_type_defs
                            .insert((m.clone(), name.to_owned()), def);
                    }
                } else if let Some(name) = n.name.strip_prefix(TYPELIST_PREFIX) {
                    if let Some(def) = dec_typedef(sym) {
                        t.imported_type_list_defs
                            .insert((m.clone(), name.to_owned()), def);
                    }
                } else if let Some(name) = n.name.strip_prefix(IFACE_PREFIX) {
                    if let Some(info) = dec_iface(sym) {
                        t.imported_ifaces
                            .insert((m.clone(), name.to_owned()), info.iface.name.clone());
                        for (i, (mname, _)) in info.iface.methods.iter().enumerate() {
                            t.methods
                                .entry(mname.clone())
                                .or_default()
                                .push((info.iface.name.clone(), i));
                        }
                        t.ifaces.insert(info.iface.name.clone(), info);
                    }
                } else if let Some(fname) = n.name.strip_prefix(FN_PREFIX) {
                    let fsym = names
                        .iter()
                        .find(|o| {
                            o.name == fname && !matches!(o.kind, NameKind::Constructor { .. })
                        })
                        .map(|o| o.symbol.clone());
                    if let (Some(fsym), Some(f)) = (fsym, dec_fn_type(sym)) {
                        t.fn_types.insert(fsym, f);
                    }
                } else if let Some(fname) = n.name.strip_prefix(FN_IMP_PREFIX) {
                    let fsym = names
                        .iter()
                        .find(|o| {
                            o.name == fname && !matches!(o.kind, NameKind::Constructor { .. })
                        })
                        .map(|o| o.symbol.clone());
                    if let (Some(fsym), Some(imps)) = (fsym, dec_fn_implicits(sym)) {
                        t.fn_implicits.insert(fsym, imps);
                    }
                } else if let Some(fname) = n.name.strip_prefix(FN_IMP_ANA_PREFIX) {
                    let fsym = names
                        .iter()
                        .find(|o| {
                            o.name == fname && !matches!(o.kind, NameKind::Constructor { .. })
                        })
                        .map(|o| o.symbol.clone());
                    if let (Some(fsym), Some(ana)) = (fsym, dec_fn_analysis(sym)) {
                        t.fn_implicit_analyses.insert(fsym, ana);
                    }
                } else if n.name.starts_with(FN_ZERO_PREFIX) {
                    t.zero_fns.insert(sym.to_owned());
                } else if let Some(cname) = n.name.strip_prefix(CTOR_PREFIX) {
                    let csym = names
                        .iter()
                        .find(|o| o.name == cname && matches!(o.kind, NameKind::Constructor { .. }))
                        .map(|o| o.symbol.clone());
                    if let (Some(csym), Some(f)) = (csym, dec_fn_type(sym)) {
                        t.ctor_types.insert(csym, f);
                    }
                } else if let Some(cname) = n.name.strip_prefix(CTOR_IMP_PREFIX) {
                    let csym = names
                        .iter()
                        .find(|o| o.name == cname && matches!(o.kind, NameKind::Constructor { .. }))
                        .map(|o| o.symbol.clone());
                    if let (Some(csym), Some(imps)) = (csym, dec_fn_implicits(sym)) {
                        t.ctor_implicits.insert(csym, imps);
                    }
                } else if n.name.starts_with(REC_PREFIX) {
                    if let Some(r) = dec_record(sym) {
                        for (f, _) in &r.fields {
                            let e = t.fields.entry(f.clone()).or_default();
                            if !e.contains(&r.name) {
                                e.push(r.name.clone());
                            }
                        }
                        t.record_ctors.insert(r.ctor_sym.clone(), r.name.clone());
                        t.ctor_types
                            .insert(r.ctor_sym.clone(), record_ctor_fn_type(&r, t));
                        t.records.insert(r.name.clone(), r);
                    }
                } else if n.name.starts_with(FIX_PREFIX) || n.name.starts_with(PREFIX_PREFIX) {
                    t.fixities.insert_hidden(&n.name, sym);
                } else if n.name.starts_with(DATA_PREFIX) {
                    if let Some(d) = dec_data(sym) {
                        t.data_defs.insert(d.name.clone(), d);
                    }
                } else if n.name.starts_with(IMPL_PREFIX)
                    && let Some(i) = dec_instance(sym)
                    && !t.instances.iter().any(|o| o.symbol == i.symbol)
                {
                    t.instances.push(i);
                } else if let Some(isym) = n.name.strip_prefix(IMPL_VC_PREFIX)
                    && let Some(vcs) = dec_value_contexts(sym)
                {
                    t.impl_value_contexts.insert(isym.to_owned(), vcs);
                } else if n.name.starts_with(HINT_PREFIX) {
                    t.hints.insert(sym.to_owned());
                } else if let Some(rest) = n.name.strip_prefix(GADT_DEF_PREFIX)
                    && let Some((q, p)) = rest.split_once(GS)
                    && let Some(ty) = Ty::decode(sym)
                {
                    t.gadt_implicit_defaults
                        .insert((q.to_owned(), p.to_owned()), ty);
                }
            }
        }
    }

    /// The hidden names that carry the tables of this file to other inputs.
    pub(super) fn export_tables(
        &self,
        top_decls: &[(ModulePath, &CstNode)],
    ) -> Vec<(ModulePath, ExportedName)> {
        let t = self.tables.clone();
        let mut out = Vec::new();
        let mut impl_index = 0usize;
        for (ns, td) in top_decls {
            if let Some(dd) = td.child_rule("DataDecl")
                && let Some(n) = dd
                    .child_rule("DataDeclBody")
                    .and_then(|b| b.child_rule("DataTypeName"))
            {
                let name = clean_idr_name(n);
                let public = is_exported(dd);
                if let Some(q) = t.types.get(&(ns.clone(), name.clone())) {
                    out.push((
                        ns.clone(),
                        hidden(format!("{TYPE_PREFIX}{name}"), q.clone(), public),
                    ));
                    if let Some(di) = t.data_defs.get(q) {
                        out.push((
                            ns.clone(),
                            hidden(format!("{DATA_PREFIX}{name}"), enc_data(di), public),
                        ));
                        for p in &di.implicit_params {
                            if let Some(def_ty) =
                                t.gadt_implicit_defaults.get(&(q.clone(), p.clone()))
                            {
                                out.push((
                                    ns.clone(),
                                    hidden(
                                        format!("{GADT_DEF_PREFIX}{q}{GS}{p}"),
                                        def_ty.encode(),
                                        public,
                                    ),
                                ));
                            }
                        }
                    }
                }
                let pub_ctors = is_public_data(dd);
                for ((m, cname), (sym, _, _)) in &self.known_ctors {
                    if m == ns
                        && let Some(f) = t.ctor_types.get(sym)
                    {
                        out.push((
                            ns.clone(),
                            hidden(format!("{CTOR_PREFIX}{cname}"), enc_fn_type(f), pub_ctors),
                        ));
                    }
                    if m == ns
                        && !t.record_ctors.contains_key(sym)
                        && let Some(imps) = t.ctor_implicits.get(sym)
                        && !imps.is_empty()
                    {
                        out.push((
                            ns.clone(),
                            hidden(
                                format!("{CTOR_IMP_PREFIX}{cname}"),
                                enc_fn_implicits(imps),
                                pub_ctors,
                            ),
                        ));
                    }
                }
            } else if let Some(rd) = td.child_rule("RecordDecl")
                && let Some(name) = record_name(rd)
                && let Some(q) = t.types.get(&(ns.clone(), name.clone()))
            {
                let public = is_exported(rd);
                out.push((
                    ns.clone(),
                    hidden(format!("{TYPE_PREFIX}{name}"), q.clone(), public),
                ));
                if has_record_body(rd)
                    && let Some(r) = t.records.get(q)
                {
                    out.push((
                        ns.clone(),
                        hidden(format!("{REC_PREFIX}{name}"), enc_record(r), public),
                    ));
                }
            } else if let Some(fd) = td.child_rule("FixDecl") {
                let public = is_exported(fd);
                if let Some((is_infix, ops)) = parse_fix_decl(fd) {
                    let tag = if is_infix { FIX_PREFIX } else { PREFIX_PREFIX };
                    for (op, (prec, right)) in ops {
                        out.push((
                            ns.clone(),
                            hidden(
                                format!("{tag}{op}"),
                                format!("{prec},{}", if right { 1 } else { 0 }),
                                public,
                            ),
                        ));
                    }
                }
            } else if let Some(id) = td.child_rule("IfaceDecl")
                && let Some(name) = iface_decl_name(id)
                && let Some(q) = t.iface_names.get(&(ns.clone(), name.clone()))
                && let Some(info) = t.ifaces.get(q)
            {
                out.push((
                    ns.clone(),
                    hidden(
                        format!("{IFACE_PREFIX}{name}"),
                        enc_iface(info),
                        is_exported(id),
                    ),
                ));
            } else if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let public = is_exported(lc);
                for nm in tyd.child_rules("Name") {
                    let raw = clean_idr_name(nm);
                    let fsym = qualified_symbol(ns, &raw);
                    if let Some(f) = t.fn_types.get(&fsym) {
                        out.push((
                            ns.clone(),
                            hidden(format!("{FN_PREFIX}{raw}"), enc_fn_type(f), public),
                        ));
                    }
                    if let Some(imps) = t.fn_implicits.get(&fsym)
                        && !imps.is_empty()
                    {
                        out.push((
                            ns.clone(),
                            hidden(
                                format!("{FN_IMP_PREFIX}{raw}"),
                                enc_fn_implicits(imps),
                                public,
                            ),
                        ));
                    }
                    if let Some(ana) = t.fn_implicit_analyses.get(&fsym) {
                        out.push((
                            ns.clone(),
                            hidden(
                                format!("{FN_IMP_ANA_PREFIX}{raw}"),
                                enc_fn_analysis(ana),
                                public,
                            ),
                        ));
                    }
                    if t.zero_fns.contains(&fsym) {
                        out.push((
                            ns.clone(),
                            hidden(format!("{FN_ZERO_PREFIX}{raw}"), fsym.clone(), public),
                        ));
                    }
                    if t.hints.contains(&fsym) {
                        out.push((
                            ns.clone(),
                            hidden(format!("{HINT_PREFIX}{raw}"), fsym.clone(), public),
                        ));
                    }
                    if let Some(def) = t.type_defs.get(&(ns.clone(), raw.clone()))
                        && let Some(enc) = enc_typedef(def)
                    {
                        out.push((
                            ns.clone(),
                            hidden(format!("{TYPEDEF_PREFIX}{raw}"), enc, public),
                        ));
                    }
                    if let Some(def) = t.type_list_defs.get(&(ns.clone(), raw.clone()))
                        && let Some(enc) = enc_typedef(def)
                    {
                        out.push((
                            ns.clone(),
                            hidden(format!("{TYPELIST_PREFIX}{raw}"), enc, public),
                        ));
                    }
                }
            } else if let Some(idecl) = td.child_rule("ImplDecl") {
                let named = impl_header(idecl).and_then(|h| h.named);
                let sym = impl_symbol(ns, impl_index, named.as_deref());
                impl_index += 1;
                if let Some(inst) = t.instances.iter().find(|i| i.symbol == sym) {
                    out.push((
                        ns.clone(),
                        hidden(
                            format!("{IMPL_PREFIX}{sym}"),
                            enc_instance(inst),
                            is_exported(idecl),
                        ),
                    ));
                    if let Some(vcs) = t.impl_value_contexts.get(&sym) {
                        out.push((
                            ns.clone(),
                            hidden(
                                format!("{IMPL_VC_PREFIX}{sym}"),
                                enc_value_contexts(vcs),
                                is_exported(idecl),
                            ),
                        ));
                    }
                }
            } else if let Some(red) = td.child_rule("RunElabDecl")
                && let Some(derived) = t.derived_impls.get(&red.span.start.offset)
            {
                for d in derived {
                    if let Some(inst) = t.instances.iter().find(|i| i.symbol == d.symbol) {
                        out.push((
                            ns.clone(),
                            hidden(
                                format!("{IMPL_PREFIX}{}", d.symbol),
                                enc_instance(inst),
                                true,
                            ),
                        ));
                    }
                }
            }
        }
        out
    }

    fn read_data_decl(&mut self, ns: &ModulePath, dd: &CstNode, t: &mut Tables) {
        let Some(body) = dd.child_rule("DataDeclBody") else {
            return;
        };
        let Some(name) = body.child_rule("DataTypeName").map(clean_idr_name) else {
            return;
        };
        let qname = qualified_name(ns, &name);
        if let Some(sd) = body.child_rule("SimpleData") {
            let params: Vec<String> = sd
                .child_rules("Name")
                .into_iter()
                .map(clean_idr_name)
                .collect();
            let result = Ty::apps(
                Ty::Con(qname.clone()),
                params.iter().map(|p| Ty::var(p)).collect(),
            );
            let mut ctors = Vec::new();
            for sc in sd.child_rules("SimpleCon") {
                let Some(dcn) = sc.child_rule("DataConstructorName") else {
                    continue;
                };
                let cname = clean_idr_name(dcn);
                let args: Vec<Ty> = sc
                    .child_rules("ArgExpr")
                    .into_iter()
                    .map(|a| self.read_ty(a, t))
                    .collect();
                if let Some((sym, tag, _)) = self.known_ctors.get(&(ns.clone(), cname.clone())) {
                    let sym = sym.clone();
                    let tag = *tag;
                    t.ctor_types.insert(
                        sym.clone(),
                        FnType::plain(Ty::arrows(args.clone(), result.clone())),
                    );
                    ctors.push(DataCtorInfo {
                        name: cname,
                        sym,
                        tag,
                        arg_tys: args,
                    });
                }
            }
            t.data_defs.insert(
                qname.clone(),
                DataInfo {
                    name: qname.clone(),
                    params,
                    implicit_params: Vec::new(),
                    ctors,
                },
            );
        }
        if let Some(gd) = body.child_rule("GadtData") {
            let mut params = Vec::new();
            let mut ctors = Vec::new();
            // `data View : List a -> Type` has the argument `a`, which its types do not show.
            let mut hidden = Vec::new();
            let mut kind_implicits = Vec::new();
            if let Some(kind) = gd.child_rule("TypeExpr") {
                let mut cur_te = Some(kind);
                while let Some(te) = cur_te {
                    let Some(b) = te.child_rule("Binder") else {
                        break;
                    };
                    let Some(pi) = b.children.iter().find(|c| !c.is_token) else {
                        break;
                    };
                    if pi.kind == "DefaultImplicitPi"
                        && let Some(se) = pi.child_rule("SimpleExpr")
                        && let Some(pbl) = pi.child_rule("PiBindListName")
                    {
                        let def_ty = self.read_node_bound(se, t, 0, &BTreeSet::new());
                        if def_ty != Ty::Undetermined {
                            for bn in pbl.child_rules("BinderName") {
                                let pname = bn.collect_text().trim().to_owned();
                                if pname != "_" {
                                    t.gadt_implicit_defaults
                                        .insert((qname.clone(), pname), def_ty.clone());
                                }
                            }
                        }
                    }
                    cur_te = pi
                        .child_rule("TypeExpr")
                        .or_else(|| pi.children.iter().rfind(|c| c.kind == "TypeExpr"));
                }
                let kind_ty = self.read_fn_type(Some(kind), t).ty;
                kind_ty.free_vars(&mut hidden);
                let mut kcur = &kind_ty;
                while let Ty::Pi {
                    name,
                    implicit,
                    dom,
                    cod,
                    ..
                } = kcur
                {
                    if *implicit
                        && let Some(n) = name
                        && !super::hole::is_kind(dom)
                        && !hidden.contains(n)
                        && !kind_implicits.contains(n)
                    {
                        kind_implicits.push(n.clone());
                    }
                    kcur = cod;
                }
            }
            let mut implicit_params = hidden.clone();
            implicit_params.extend(kind_implicits);
            let had_entry = t.data_defs.contains_key(&qname);
            if !had_entry && !implicit_params.is_empty() {
                t.data_defs.insert(
                    qname.clone(),
                    DataInfo {
                        name: qname.clone(),
                        params: Vec::new(),
                        implicit_params: implicit_params.clone(),
                        ctors: Vec::new(),
                    },
                );
            }
            let prev_ctor = self.in_gadt_ctor.replace(qname.clone());
            for cd in gd.find_all("ConDecl") {
                let ctor_te = cd.child_rule("TypeExpr");
                let mut fty = self.read_fn_type(ctor_te, t);
                if !hidden.is_empty() {
                    fty.ty = mark_hidden(&fty.ty);
                }
                let kinds = super::implicits::read_implicit_kinds(ctor_te);
                let ctor_imps = super::implicits::extract_fn_implicits(&fty.ty, &kinds);
                let (arg_tys, res_ty) = explicit_doms_and_result(&fty.ty);
                if params.is_empty()
                    && let (_, spine_args) = res_ty.spine()
                {
                    for a in spine_args {
                        if let Ty::Var(v) = a
                            && !params.contains(v)
                        {
                            params.push(v.clone());
                        }
                    }
                }
                for dcn in cd.child_rules("DataConstructorName") {
                    let cname = clean_idr_name(dcn);
                    if let Some((sym, tag, _)) = self.known_ctors.get(&(ns.clone(), cname.clone()))
                    {
                        let sym = sym.clone();
                        let tag = *tag;
                        t.ctor_types.insert(sym.clone(), fty.clone());
                        if !ctor_imps.is_empty() {
                            t.ctor_implicits.insert(sym.clone(), ctor_imps.clone());
                        }
                        ctors.push(DataCtorInfo {
                            name: cname,
                            sym,
                            tag,
                            arg_tys: arg_tys.clone(),
                        });
                    }
                }
            }
            self.in_gadt_ctor = prev_ctor;
            if !had_entry {
                t.data_defs.insert(
                    qname.clone(),
                    DataInfo {
                        name: qname,
                        params,
                        implicit_params,
                        ctors,
                    },
                );
            }
        }
    }

    fn read_record_decl(&mut self, ns: &ModulePath, rd: &CstNode, t: &mut Tables) {
        if !has_record_body(rd) {
            return;
        }
        let Some(name) = record_name(rd) else {
            return;
        };
        let qname = qualified_name(ns, &name);
        let mut params = Vec::new();
        let mut param_implicits = Vec::new();
        if let Some(body) = rd.child_rule("RecordBody") {
            for p in body.child_rules("RecordParam") {
                if let Some(u) = p.child_rule("UserName") {
                    params.push(u.collect_text().trim().to_owned());
                    param_implicits.push(false);
                } else {
                    let is_imp = p
                        .child_rule("TypedArg")
                        .is_some_and(|ta| ta.child_rule("LBrace").is_some());
                    for b in p.find_all("BinderName") {
                        params.push(b.collect_text().trim().to_owned());
                        param_implicits.push(is_imp);
                    }
                }
            }
        }
        let mut bound: BTreeSet<String> = params.iter().cloned().collect();
        let raw_fields = record_fields_meta(rd);
        let mut all_typed = Vec::with_capacity(raw_fields.len());
        let mut fields = Vec::new();
        let mut field_metas = Vec::new();
        let mut erased_fields = Vec::new();
        for f in raw_fields {
            let fty = self.read_node_bound(f.te, t, 0, &bound);
            bound.insert(f.name.clone());
            all_typed.push((f.name.clone(), f.implicit, f.auto, f.erased, fty.clone()));
            if f.erased {
                erased_fields.push(ErasedField {
                    name: f.name,
                    before: (!f.implicit).then_some(fields.len()),
                });
            } else {
                fields.push((f.name, fty));
                field_metas.push(RecordFieldMeta {
                    implicit: f.implicit,
                    auto: f.auto,
                });
            }
        }
        let cname = record_ctor_name(rd, &name);
        let Some((ctor_sym, tag, _)) = self.known_ctors.get(&(ns.clone(), cname)).cloned() else {
            return;
        };
        let rns = ns.child(&name);
        let info = RecordInfo {
            name: qname.clone(),
            params,
            param_implicits,
            ctor_sym: ctor_sym.clone(),
            tag,
            proj_syms: fields
                .iter()
                .map(|(f, _)| qualified_symbol(&rns, f))
                .collect(),
            fields,
            field_metas,
            erased_fields,
        };
        let mut ctor_constraints = Vec::new();
        let mut ctor_ty = info.ty();
        for (fname, implicit, auto, erased, fty) in all_typed.into_iter().rev() {
            if !erased
                && auto
                && let Some(c) = ty_to_constraint(&fty, t)
            {
                ctor_constraints.push(c);
            }
            ctor_ty = Ty::Pi {
                name: Some(fname),
                implicit,
                quantity: if erased {
                    Quantity::Zero
                } else {
                    Quantity::Many
                },
                dom: Box::new(fty),
                cod: Box::new(ctor_ty),
            };
        }
        ctor_constraints.reverse();
        t.record_ctors.insert(ctor_sym.clone(), qname.clone());
        t.ctor_types.insert(
            ctor_sym,
            FnType {
                ty: ctor_ty,
                constraints: ctor_constraints,
            },
        );
        for (f, _) in &info.fields {
            let e = t.fields.entry(f.clone()).or_default();
            if !e.contains(&qname) {
                e.push(qname.clone());
            }
        }
        t.records.insert(qname, info);
    }

    fn read_iface_decl(&mut self, ns: &ModulePath, id: &CstNode, t: &mut Tables) {
        let Some(name) = iface_decl_name(id) else {
            return;
        };
        let qname = qualified_name(ns, &name);
        let params = iface_params(id);
        let determining = iface_determining(id, &params);
        let mut supers = Vec::new();
        let mut cur = iface_body(id).and_then(|b| b.child_rule("Constraints"));
        while let Some(c) = cur {
            if let Some(ae) = c.child_rule("AppExpr")
                && let Some(con) = self.read_constraint(ae, t)
            {
                supers.push(con);
            }
            cur = c.child_rule("Constraints");
        }
        let (claims, defs) = iface_items(id);
        let methods_and_imps: Vec<((String, Ty), Vec<super::implicits::ImplicitParam>)> = claims
            .iter()
            .map(|(n, te)| {
                let ty = self.read_fn_type(Some(te), t).ty;
                let kinds = super::implicits::read_implicit_kinds(Some(te));
                let imps = super::implicits::extract_fn_implicits(&ty, &kinds);
                ((n.clone(), ty), imps)
            })
            .collect();
        let (methods, method_implicits): (Vec<_>, Vec<_>) = methods_and_imps.into_iter().unzip();
        let defaults = methods
            .iter()
            .map(|(m, _)| {
                defs.iter()
                    .any(|d| extract_clause_lhs(d, &t.fixities).is_some_and(|l| l.head == *m))
                    .then(|| qualified_symbol(&ns.child(&name), &format!("__default_{m}")))
            })
            .collect();
        let dict_ctor = format!("__dict{name}");
        let Some((ctor_sym, tag, _)) = self.known_ctors.get(&(ns.clone(), dict_ctor)).cloned()
        else {
            return;
        };
        for (i, (m, _)) in methods.iter().enumerate() {
            t.methods
                .entry(m.clone())
                .or_default()
                .push((qname.clone(), i));
        }
        t.ifaces.insert(
            qname.clone(),
            IfaceInfo {
                iface: Interface {
                    name: qname,
                    params,
                    supers,
                    methods,
                },
                ctor_sym,
                tag,
                defaults,
                determining,
                method_implicits,
            },
        );
    }

    fn read_impl_decl(
        &mut self,
        ns: &ModulePath,
        idecl: &CstNode,
        index: usize,
        t: &Tables,
    ) -> ReadImpl {
        let Some(h) = impl_header(idecl) else {
            return ReadImpl::Malformed;
        };
        let Some(iface) = self.lookup_iface(&clean_idr_name(h.iface), t) else {
            return ReadImpl::Skipped;
        };
        let head: Vec<Ty> = h.heads.iter().map(|n| self.read_ty(n, t)).collect();
        let bound = BTreeSet::new();
        let context = h
            .context
            .iter()
            .flat_map(|c| self.read_constraints_app_expr_ex(c, t, 0, &bound).0)
            .collect();
        let mut vcs = Vec::new();
        for (name, te) in &h.value_contexts {
            let ty = self.read_node_bound(te, t, 0, &bound);
            if ty_to_constraint(&ty, t).is_none() && ty != Ty::Undetermined {
                vcs.push(ValueContextParam {
                    name: name.clone(),
                    ty,
                });
            }
        }
        ReadImpl::Instance(
            Instance {
                iface,
                head,
                context,
                symbol: impl_symbol(ns, index, h.named.as_deref()),
                named: h.named,
            },
            vcs,
        )
    }

    /// The qualified name of an interface named `raw` from the current namespace.
    pub(super) fn lookup_iface(&self, raw: &str, t: &Tables) -> Option<String> {
        if let Some((q, name)) = split_qualified(raw) {
            if let Some(m) = self.qualifier_module(q) {
                return t
                    .iface_names
                    .get(&(m.clone(), name.to_owned()))
                    .or_else(|| t.imported_ifaces.get(&(m, name.to_owned())))
                    .cloned();
            }
            if self.imports.stdlib_qualifiers.contains(q)
                || is_stdlib_module(&ModulePath::from_dotted(q))
            {
                return self.lookup_iface(name, t);
            }
            return None;
        }
        for m in self.cur_ns.ancestors() {
            if let Some(q) = t.iface_names.get(&(m, raw.to_owned())) {
                return Some(q.clone());
            }
        }
        t.iface_names
            .iter()
            .chain(t.imported_ifaces.iter())
            .find(|((_, n), _)| n == raw)
            .map(|(_, q)| q.clone())
    }

    /// The qualified name of a data or record type named `raw` from the current namespace.
    pub(super) fn lookup_type(&self, raw: &str, t: &Tables) -> Option<String> {
        if let Some((q, name)) = split_qualified(raw) {
            if let Some(m) = self.qualifier_module(q) {
                return t
                    .types
                    .get(&(m.clone(), name.to_owned()))
                    .or_else(|| t.imported_types.get(&(m, name.to_owned())))
                    .cloned();
            }
            if self.imports.stdlib_qualifiers.contains(q)
                || is_stdlib_module(&ModulePath::from_dotted(q))
            {
                return self.lookup_type(name, t);
            }
            return None;
        }
        for m in self.cur_ns.ancestors() {
            if let Some(q) = t.types.get(&(m, raw.to_owned())) {
                return Some(q.clone());
            }
        }
        t.types
            .iter()
            .chain(t.imported_types.iter())
            .find(|((_, n), _)| n == raw)
            .map(|(_, q)| q.clone())
    }

    fn read_run_elab_derive(
        &self,
        ns: &ModulePath,
        red: &CstNode,
        elab_idx: usize,
        t: &mut Tables,
    ) -> bool {
        let Some(spec) = parse_run_elab_derive(red) else {
            return false;
        };
        let mut derived = Vec::new();
        for (ti, target_raw) in spec.targets.iter().enumerate() {
            let short = target_raw.rsplit('.').next().unwrap_or(target_raw);
            let Some(qname) = self.lookup_type(target_raw, t).or_else(|| {
                (target_raw != short)
                    .then(|| self.lookup_type(short, t))
                    .flatten()
            }) else {
                return false;
            };
            let params: Vec<String> = if let Some(di) = t.data_defs.get(&qname) {
                di.params.clone()
            } else if let Some(r) = t.records.get(&qname) {
                r.params.clone()
            } else {
                return false;
            };
            let target_ty = Ty::apps(
                Ty::Con(qname.clone()),
                params.iter().map(|p| Ty::var(p)).collect(),
            );
            for (ii, iface_raw) in spec.ifaces.iter().enumerate() {
                let short_i = iface_raw.rsplit('.').next().unwrap_or(iface_raw);
                if !KNOWN_DERIVE_IFACES.contains(&short_i) {
                    continue;
                }
                let Some(iface_q) = self.lookup_iface(iface_raw, t) else {
                    continue;
                };
                let Some(info) = t.ifaces.get(&iface_q).cloned() else {
                    continue;
                };
                let head = if info.iface.params.len() >= 2 {
                    let mut h = vec![target_ty.clone()];
                    for p in info.iface.params.iter().skip(1) {
                        h.push(Ty::var(p));
                    }
                    h
                } else {
                    vec![target_ty.clone()]
                };
                let context: Vec<Constraint> = if matches!(
                    short_i,
                    "Eq" | "Ord"
                        | "Show"
                        | "Hashable"
                        | "Pretty"
                        | "PrettyVal"
                        | "DecEq"
                        | "Semigroup"
                        | "Monoid"
                ) {
                    params
                        .iter()
                        .map(|p| Constraint {
                            iface: iface_q.clone(),
                            args: vec![Ty::var(p)],
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let sym = qualified_symbol(
                    ns,
                    &format!("__elab_{elab_idx}_{ti}_{ii}_{short}_{short_i}"),
                );
                t.instances.push(Instance {
                    iface: iface_q.clone(),
                    head,
                    context: context.clone(),
                    symbol: sym.clone(),
                    named: None,
                });
                derived.push(DerivedImpl {
                    symbol: sym,
                    target: qname.clone(),
                    iface: iface_q,
                    context,
                });
            }
        }
        t.derived_impls.insert(red.span.start.offset, derived);
        true
    }

    fn register_builtins(&mut self, t: &mut Tables) {
        let a = || Ty::var("a");
        let b = || Ty::var("b");
        let ty = || Ty::var("ty");
        let f = || Ty::var("f");
        let m = || Ty::var("m");
        let has_ty = |t: &Tables, name: &str| {
            t.types.keys().any(|(_, n)| n == name)
                || t.imported_types.keys().any(|(_, n)| n == name)
        };
        let has_iface = |t: &Tables, name: &str| {
            t.iface_names.keys().any(|(_, n)| n == name)
                || t.imported_ifaces.keys().any(|(_, n)| n == name)
        };

        type BuiltinTypeDef<'a> = (&'a str, Vec<&'a str>, Vec<(&'a str, Vec<Ty>)>);
        let builtin_types: Vec<BuiltinTypeDef<'_>> = vec![
            (
                "Nat",
                vec![],
                vec![("Z", vec![]), ("S", vec![Ty::con("Nat")])],
            ),
            ("Bool", vec![], vec![("False", vec![]), ("True", vec![])]),
            (
                "Ordering",
                vec![],
                vec![("LT", vec![]), ("EQ", vec![]), ("GT", vec![])],
            ),
            (
                "Maybe",
                vec!["a"],
                vec![("Nothing", vec![]), ("Just", vec![a()])],
            ),
            (
                "Either",
                vec!["a", "b"],
                vec![("Left", vec![a()]), ("Right", vec![b()])],
            ),
            (
                "List",
                vec!["a"],
                vec![
                    ("Nil", vec![]),
                    ("Cons", vec![a(), Ty::app(Ty::con("List"), a())]),
                ],
            ),
            (
                "List1",
                vec!["a"],
                vec![(":::", vec![a(), Ty::app(Ty::con("List"), a())])],
            ),
            ("NonEmpty", vec!["xs"], vec![("IsNonEmpty", vec![])]),
            ("Pair", vec!["a", "b"], vec![("_Tuple2", vec![a(), b()])]),
            ("Unit", vec![], vec![("MkUnit", vec![])]),
            (
                "Dec",
                vec!["p"],
                vec![
                    ("Yes", vec![Ty::var("p")]),
                    ("No", vec![Ty::arrow(Ty::var("p"), Ty::con("Void"))]),
                ],
            ),
            ("Equal", vec!["a", "b"], vec![("Refl", vec![])]),
            (
                "DPair",
                vec!["a", "p"],
                vec![("MkDPair", vec![a(), Ty::Undetermined])],
            ),
            (
                "Exists",
                vec!["p"],
                vec![(
                    "Evidence",
                    vec![Ty::Undetermined, Ty::app(Ty::var("p"), a())],
                )],
            ),
            (
                "Fin",
                vec!["n"],
                vec![("FZ", vec![]), ("FS", vec![Ty::app(Ty::con("Fin"), a())])],
            ),
            (
                "LTE",
                vec!["m", "n"],
                vec![
                    ("LTEZero", vec![]),
                    ("LTESucc", vec![Ty::apps(Ty::con("LTE"), vec![a(), b()])]),
                ],
            ),
            (
                "SnocList",
                vec!["a"],
                vec![
                    ("Lin", vec![]),
                    (":<", vec![Ty::app(Ty::con("SnocList"), a()), a()]),
                ],
            ),
            (
                "Reflects",
                vec!["p", "b"],
                vec![
                    ("RTrue", vec![Ty::var("p")]),
                    ("RFalse", vec![Ty::arrow(Ty::var("p"), Ty::con("Void"))]),
                ],
            ),
            ("File", vec![], vec![("FHandle", vec![Ty::Undetermined])]),
            (
                "IORes",
                vec!["a"],
                vec![("MkIORes", vec![a(), Ty::Undetermined])],
            ),
            ("Identity", vec!["a"], vec![("Id", vec![a()])]),
            (
                "Prec",
                vec![],
                vec![
                    ("Open", vec![]),
                    ("Equal", vec![]),
                    ("App", vec![]),
                    ("PrefixMinus", vec![]),
                    ("User", vec![Ty::con("Nat")]),
                ],
            ),
        ];
        for (name, params, ctors) in builtin_types {
            if has_ty(t, name) {
                continue;
            }
            t.types
                .insert((ModulePath(Vec::new()), name.to_owned()), name.to_owned());
            let res_ty = Ty::apps(Ty::con(name), params.iter().map(|p| Ty::var(p)).collect());
            let mut c_infos = Vec::with_capacity(ctors.len());
            for (cname, arg_tys) in ctors {
                let tag = self.ctors.get_or_register(cname, arg_tys.len());
                t.ctor_types
                    .entry(cname.to_owned())
                    .or_insert_with(|| FnType::plain(Ty::arrows(arg_tys.clone(), res_ty.clone())));
                c_infos.push(DataCtorInfo {
                    name: cname.to_owned(),
                    sym: cname.to_owned(),
                    tag,
                    arg_tys,
                });
            }
            t.data_defs.entry(name.to_owned()).or_insert(DataInfo {
                name: name.to_owned(),
                params: params.into_iter().map(ToOwned::to_owned).collect(),
                implicit_params: Vec::new(),
                ctors: c_infos,
            });
        }

        let str_ty = || Ty::con("String");
        let bool_t = || Ty::con("Bool");
        let ord_t = || Ty::con("Ordering");
        let prec_t = || Ty::con("Prec");

        type BuiltinIfaceMethod<'a> = (&'a str, Ty, Option<&'a str>);
        type BuiltinIfaceDef<'a> = (
            &'a str,
            Vec<&'a str>,
            Vec<usize>,
            Vec<Constraint>,
            Vec<BuiltinIfaceMethod<'a>>,
        );
        let num = || {
            vec![Constraint {
                iface: "Num".to_owned(),
                args: vec![ty()],
            }]
        };
        let list = |t: Ty| Ty::app(Ty::con("List"), t);
        let stream = |t: Ty| Ty::app(Ty::con("Stream"), t);
        if !has_ty(t, "Subset") {
            t.types.insert(
                (ModulePath(Vec::new()), "Subset".to_owned()),
                "Subset".to_owned(),
            );
            let tag = self.ctors.get_or_register("Element", 2);
            let res_ty = Ty::apps(Ty::con("Subset"), vec![a(), Ty::var("p")]);
            let pred_ty = Ty::app(Ty::var("p"), a());
            let ctor_ty = Ty::Pi {
                name: Some("fst".to_owned()),
                implicit: false,
                quantity: Quantity::Many,
                dom: Box::new(a()),
                cod: Box::new(Ty::Pi {
                    name: Some("snd".to_owned()),
                    implicit: false,
                    quantity: Quantity::Zero,
                    dom: Box::new(pred_ty.clone()),
                    cod: Box::new(res_ty),
                }),
            };
            t.ctor_types
                .entry("Element".to_owned())
                .or_insert_with(|| FnType::plain(ctor_ty));
            t.data_defs.entry("Subset".to_owned()).or_insert(DataInfo {
                name: "Subset".to_owned(),
                params: vec!["a".to_owned(), "p".to_owned()],
                implicit_params: Vec::new(),
                ctors: vec![DataCtorInfo {
                    name: "Element".to_owned(),
                    sym: "Element".to_owned(),
                    tag,
                    arg_tys: vec![a(), pred_ty],
                }],
            });
        }

        let builtin_ifaces: Vec<BuiltinIfaceDef<'_>> = vec![
            (
                "Interpolation",
                vec!["ty"],
                vec![],
                vec![],
                vec![("interpolate", Ty::arrow(ty(), str_ty()), None)],
            ),
            (
                "Num",
                vec!["ty"],
                vec![],
                vec![],
                vec![
                    ("+", Ty::arrows(vec![ty(), ty()], ty()), None),
                    ("*", Ty::arrows(vec![ty(), ty()], ty()), None),
                    ("fromInteger", Ty::arrow(Ty::con("Integer"), ty()), None),
                ],
            ),
            (
                "Neg",
                vec!["ty"],
                vec![],
                num(),
                vec![
                    ("negate", Ty::arrow(ty(), ty()), None),
                    ("-", Ty::arrows(vec![ty(), ty()], ty()), None),
                ],
            ),
            (
                "Abs",
                vec!["ty"],
                vec![],
                num(),
                vec![("abs", Ty::arrow(ty(), ty()), None)],
            ),
            (
                "Fractional",
                vec!["ty"],
                vec![],
                num(),
                vec![
                    ("/", Ty::arrows(vec![ty(), ty()], ty()), None),
                    (
                        "recip",
                        Ty::arrow(ty(), ty()),
                        Some("__bd_Fractional_recip"),
                    ),
                ],
            ),
            (
                "Integral",
                vec!["ty"],
                vec![],
                num(),
                vec![
                    ("div", Ty::arrows(vec![ty(), ty()], ty()), None),
                    ("mod", Ty::arrows(vec![ty(), ty()], ty()), None),
                ],
            ),
            (
                "FromString",
                vec!["ty"],
                vec![],
                vec![],
                vec![("fromString", Ty::arrow(str_ty(), ty()), None)],
            ),
            (
                "Eq",
                vec!["ty"],
                vec![],
                vec![],
                vec![
                    (
                        "==",
                        Ty::arrows(vec![ty(), ty()], bool_t()),
                        Some("__bd_Eq_eq"),
                    ),
                    (
                        "/=",
                        Ty::arrows(vec![ty(), ty()], bool_t()),
                        Some("__bd_Eq_ne"),
                    ),
                ],
            ),
            (
                "Ord",
                vec!["ty"],
                vec![],
                vec![Constraint {
                    iface: "Eq".to_owned(),
                    args: vec![ty()],
                }],
                vec![
                    (
                        "compare",
                        Ty::arrows(vec![ty(), ty()], ord_t()),
                        Some("__bd_Ord_compare"),
                    ),
                    (
                        "<",
                        Ty::arrows(vec![ty(), ty()], bool_t()),
                        Some("__bd_Ord_lt"),
                    ),
                    (
                        ">",
                        Ty::arrows(vec![ty(), ty()], bool_t()),
                        Some("__bd_Ord_gt"),
                    ),
                    (
                        "<=",
                        Ty::arrows(vec![ty(), ty()], bool_t()),
                        Some("__bd_Ord_le"),
                    ),
                    (
                        ">=",
                        Ty::arrows(vec![ty(), ty()], bool_t()),
                        Some("__bd_Ord_ge"),
                    ),
                    (
                        "max",
                        Ty::arrows(vec![ty(), ty()], ty()),
                        Some("__bd_Ord_max"),
                    ),
                    (
                        "min",
                        Ty::arrows(vec![ty(), ty()], ty()),
                        Some("__bd_Ord_min"),
                    ),
                ],
            ),
            (
                "Show",
                vec!["ty"],
                vec![],
                vec![],
                vec![
                    ("show", Ty::arrow(ty(), str_ty()), Some("__bd_Show_show")),
                    (
                        "showPrec",
                        Ty::arrows(vec![prec_t(), ty()], str_ty()),
                        Some("__bd_Show_showPrec"),
                    ),
                ],
            ),
            (
                "Semigroup",
                vec!["ty"],
                vec![],
                vec![],
                vec![("<+>", Ty::arrows(vec![ty(), ty()], ty()), None)],
            ),
            (
                "Monoid",
                vec!["ty"],
                vec![],
                vec![Constraint {
                    iface: "Semigroup".to_owned(),
                    args: vec![ty()],
                }],
                vec![("neutral", ty(), None)],
            ),
            (
                "Functor",
                vec!["f"],
                vec![],
                vec![],
                vec![(
                    "map",
                    Ty::arrows(
                        vec![Ty::arrow(a(), b()), Ty::app(f(), a())],
                        Ty::app(f(), b()),
                    ),
                    None,
                )],
            ),
            (
                "Applicative",
                vec!["f"],
                vec![],
                vec![Constraint {
                    iface: "Functor".to_owned(),
                    args: vec![f()],
                }],
                vec![
                    ("pure", Ty::arrow(a(), Ty::app(f(), a())), None),
                    (
                        "<*>",
                        Ty::arrows(
                            vec![Ty::app(f(), Ty::arrow(a(), b())), Ty::app(f(), a())],
                            Ty::app(f(), b()),
                        ),
                        None,
                    ),
                ],
            ),
            (
                "Monad",
                vec!["m"],
                vec![],
                vec![Constraint {
                    iface: "Applicative".to_owned(),
                    args: vec![m()],
                }],
                vec![
                    (
                        ">>=",
                        Ty::arrows(
                            vec![Ty::app(m(), a()), Ty::arrow(a(), Ty::app(m(), b()))],
                            Ty::app(m(), b()),
                        ),
                        Some("__bd_Monad_bind"),
                    ),
                    (
                        "join",
                        Ty::arrow(Ty::app(m(), Ty::app(m(), a())), Ty::app(m(), a())),
                        Some("__bd_Monad_join"),
                    ),
                ],
            ),
            (
                "Range",
                vec!["ty"],
                vec![],
                vec![],
                vec![
                    (
                        "rangeFromTo",
                        Ty::arrows(vec![ty(), ty()], list(ty())),
                        None,
                    ),
                    (
                        "rangeFromThenTo",
                        Ty::arrows(vec![ty(), ty(), ty()], list(ty())),
                        None,
                    ),
                    ("rangeFrom", Ty::arrow(ty(), stream(ty())), None),
                    (
                        "rangeFromThen",
                        Ty::arrows(vec![ty(), ty()], stream(ty())),
                        None,
                    ),
                ],
            ),
            // Only `guard`, which the comprehensions need. The methods of `Alternative` have no
            // lowering (ADR 0307), so the name of the interface stays unknown to programs.
            (
                "Alternative",
                vec!["f"],
                vec![],
                vec![],
                vec![(
                    "guard",
                    Ty::arrow(bool_t(), Ty::app(f(), Ty::con("Unit"))),
                    None,
                )],
            ),
            ("Generic", vec!["t"], vec![], vec![], vec![]),
            (
                "Meta",
                vec!["t"],
                vec![],
                vec![Constraint {
                    iface: "Generic".to_owned(),
                    args: vec![Ty::var("t")],
                }],
                vec![],
            ),
            ("Hashable", vec!["ty"], vec![], vec![], vec![]),
            ("Pretty", vec!["ty"], vec![], vec![], vec![]),
            ("PrettyVal", vec!["ty"], vec![], vec![], vec![]),
            (
                "DecEq",
                vec!["ty"],
                vec![],
                vec![],
                vec![(
                    "decEq",
                    Ty::arrows(vec![ty(), ty()], Ty::app(Ty::con("Dec"), Ty::Undetermined)),
                    None,
                )],
            ),
            ("FromInteger", vec!["ty"], vec![], vec![], vec![]),
            ("DoubleLit", vec!["ty"], vec![], vec![], vec![]),
            ("IntegerLit", vec!["ty"], vec![], vec![], vec![]),
            ("StringLit", vec!["ty"], vec![], vec![], vec![]),
            ("CharLit", vec!["ty"], vec![], vec![], vec![]),
        ];

        for (name, params, det, supers, methods) in builtin_ifaces {
            if has_iface(t, name) {
                continue;
            }
            let ctor_sym = format!("__builtin_dict_{name}");
            let arity = supers.len() + methods.len();
            let tag = self.ctors.get_or_register(&ctor_sym, arity);
            if name != "Alternative" {
                t.iface_names
                    .insert((ModulePath(Vec::new()), name.to_owned()), name.to_owned());
            }
            t.builtin_ifaces.insert(name.to_owned());
            let mut m_list = Vec::with_capacity(methods.len());
            let mut d_list = Vec::with_capacity(methods.len());
            for (i, (mname, mty, def)) in methods.into_iter().enumerate() {
                t.methods
                    .entry(mname.to_owned())
                    .or_default()
                    .push((name.to_owned(), i));
                m_list.push((mname.to_owned(), mty));
                d_list.push(def.map(ToOwned::to_owned));
            }
            let method_implicits = vec![Vec::new(); d_list.len()];
            t.ifaces.insert(
                name.to_owned(),
                IfaceInfo {
                    iface: Interface {
                        name: name.to_owned(),
                        params: params.into_iter().map(ToOwned::to_owned).collect(),
                        supers,
                        methods: m_list,
                    },
                    ctor_sym,
                    tag,
                    defaults: d_list,
                    determining: det,
                    method_implicits,
                },
            );
        }

        if let Some(fs_iface) = self.lookup_iface("FromString", t)
            && t.builtin_ifaces.contains(&fs_iface)
        {
            t.instances.push(Instance {
                iface: fs_iface,
                head: vec![str_ty()],
                context: Vec::new(),
                symbol: "__bi_FromString_String".to_owned(),
                named: None,
            });
        }

        if let Some(sg_iface) = self.lookup_iface("Semigroup", t)
            && t.builtin_ifaces.contains(&sg_iface)
        {
            t.instances.push(Instance {
                iface: sg_iface,
                head: vec![str_ty()],
                context: Vec::new(),
                symbol: "__bi_Semigroup_String".to_owned(),
                named: None,
            });
        }

        // An implementation of `Monad` holds the other two, so they are there together.
        let classes = ["Functor", "Applicative", "Monad"];
        let builtin = classes.map(|class| {
            self.lookup_iface(class, t)
                .filter(|q| t.builtin_ifaces.contains(q))
        });
        for (class, q) in classes.into_iter().zip(builtin.iter().flatten()) {
            if builtin.contains(&None) {
                break;
            }
            for (name, head) in [
                ("IO", Ty::con("IO")),
                ("Maybe", Ty::con("Maybe")),
                ("List", Ty::con("List")),
                ("Either", Ty::app(Ty::con("Either"), a())),
            ] {
                t.instances.push(Instance {
                    iface: q.clone(),
                    head: vec![head],
                    context: Vec::new(),
                    symbol: format!("__bi_{class}_{name}"),
                    named: None,
                });
            }
        }

        if let Some(q) = self
            .lookup_iface("Functor", t)
            .filter(|q| t.builtin_ifaces.contains(q))
            && self.imports.stdlib.contains("Data.Colist")
        {
            t.instances.push(Instance {
                iface: q,
                head: vec![Ty::con("Colist")],
                context: Vec::new(),
                symbol: "__bi_Functor_Colist".to_owned(),
                named: None,
            });
        }

        let prims = [
            "Int", "Integer", "Double", "String", "Char", "Bool", "Int8", "Int16", "Int32",
            "Int64", "Bits8", "Bits16", "Bits32", "Bits64", "Nat", "Ordering",
        ];
        if t.builtin_ifaces.contains("Interpolation") {
            let imported = self
                .imports
                .stdlib
                .contains("Data.Primitives.Interpolation");
            let numbers = number::TYPES
                .iter()
                .filter(|name| imported && **name != "Double");
            for name in numbers.chain(&["String"]) {
                t.instances.push(Instance {
                    iface: "Interpolation".to_owned(),
                    head: vec![Ty::con(name)],
                    context: Vec::new(),
                    symbol: format!("__bi_Interpolation_{name}"),
                    named: None,
                });
            }
        }
        if t.builtin_ifaces.contains("Range") {
            for name in number::TYPES
                .iter()
                .filter(|name| **name != "Double")
                .chain(&["Char"])
            {
                t.instances.push(Instance {
                    iface: "Range".to_owned(),
                    head: vec![Ty::con(name)],
                    context: Vec::new(),
                    symbol: format!("__bi_Range_{name}"),
                    named: None,
                });
            }
        }
        if t.builtin_ifaces.contains("Alternative") {
            for name in ["Maybe", "List"] {
                t.instances.push(Instance {
                    iface: "Alternative".to_owned(),
                    head: vec![Ty::con(name)],
                    context: Vec::new(),
                    symbol: format!("__bi_Alternative_{name}"),
                    named: None,
                });
            }
        }
        // An implementation holds that of `Num`, so the interfaces are there together.
        if number::CLASSES.iter().all(|c| {
            self.lookup_iface(c, t)
                .is_some_and(|q| t.builtin_ifaces.contains(&q))
        }) {
            let data_nat = self.imports.stdlib.contains("Data.Nat");
            for class in number::CLASSES {
                for name in number::TYPES {
                    if number::implements(class, name, data_nat) {
                        t.instances.push(Instance {
                            iface: class.to_owned(),
                            head: vec![Ty::con(name)],
                            context: Vec::new(),
                            symbol: format!("__bi_{class}_{name}"),
                            named: None,
                        });
                    }
                }
            }
        }
        for class in ["Eq", "Ord", "Show"] {
            let Some(q) = self
                .lookup_iface(class, t)
                .filter(|q| t.builtin_ifaces.contains(q))
            else {
                continue;
            };
            let mut heads: Vec<(&str, Vec<Ty>)> = prims.iter().map(|p| (*p, vec![])).collect();
            heads.extend([
                ("Unit", vec![]),
                ("List", vec![a()]),
                ("Maybe", vec![a()]),
                ("Pair", vec![a(), b()]),
                ("Either", vec![a(), b()]),
            ]);
            for (name, params) in heads {
                t.instances.push(Instance {
                    iface: q.clone(),
                    head: vec![Ty::apps(Ty::con(name), params.clone())],
                    context: params
                        .into_iter()
                        .map(|p| Constraint {
                            iface: q.clone(),
                            args: vec![p],
                        })
                        .collect(),
                    symbol: format!("__bi_{class}_{name}"),
                    named: None,
                });
            }
            if matches!(class, "Eq" | "Ord") {
                t.instances.push(Instance {
                    iface: q.clone(),
                    head: vec![Ty::app(Ty::con("Fin"), a())],
                    context: Vec::new(),
                    symbol: format!("__bi_{class}_Fin"),
                    named: None,
                });
            }
        }
    }

    /// A constraint `I t1 ... tn` written as an application.
    pub(super) fn read_constraint(&mut self, ae: &CstNode, t: &Tables) -> Option<Constraint> {
        let head = ae
            .child_rule("SimpleExpr")
            .and_then(|s| s.find_first("Name"))?;
        let iface = self.lookup_iface(&clean_idr_name(head), t)?;
        let args = ae
            .child_rules("ArgExpr")
            .into_iter()
            .map(|a| self.read_ty(a, t))
            .collect();
        Some(Constraint { iface, args })
    }

    /// A declared type with its leading constraints.
    pub(super) fn read_fn_type(&mut self, te: Option<&CstNode>, t: &Tables) -> FnType {
        let Some(te) = te else {
            return FnType::plain(Ty::Undetermined);
        };
        let mut constraints = Vec::new();
        let bound = BTreeSet::new();
        let ty = self.read_te(te, t, &mut Some(&mut constraints), 0, &bound);
        FnType {
            ty: forget_families(ty),
            constraints,
        }
    }

    /// A type written in any expression node.
    pub(super) fn read_ty(&mut self, node: &CstNode, t: &Tables) -> Ty {
        self.read_node(node, t, 0)
    }

    /// A type written in any expression node, where the names of `bound` are variables.
    pub(super) fn read_type_with(
        &mut self,
        node: &CstNode,
        t: &Tables,
        bound: &BTreeSet<String>,
    ) -> Ty {
        self.read_node_bound(node, t, 0, bound)
    }

    fn read_node(&mut self, node: &CstNode, t: &Tables, depth: usize) -> Ty {
        self.read_node_bound(node, t, depth, &BTreeSet::new())
    }

    fn read_te(
        &mut self,
        te: &CstNode,
        t: &Tables,
        constraints: &mut Option<&mut Vec<Constraint>>,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        if let Some(b) = te.child_rule("Binder") {
            return self.read_binder(b, t, constraints, depth, bound);
        }
        let Some(e) = te.child_rule("Expr") else {
            return Ty::Undetermined;
        };
        let sym = te
            .child_rule("BindSymbol")
            .map(|b| b.collect_text().trim().to_owned());
        let rest = te.child_rule("TypeExpr");
        match (sym.as_deref(), rest) {
            (Some("=>"), Some(rest)) => {
                let (cs, has_io, non_iface) = self.read_constraints_ex(e, t, depth, bound);
                let has_cs = constraints.is_some();
                let mut res = match constraints {
                    Some(v) => {
                        v.extend(cs);
                        self.read_te(rest, t, constraints, depth, bound)
                    }
                    None => self.read_te(rest, t, &mut None, depth, bound),
                };
                for (q, nty) in non_iface.into_iter().rev() {
                    res = Ty::Pi {
                        name: None,
                        implicit: true,
                        quantity: q,
                        dom: Box::new(nty),
                        cod: Box::new(res),
                    };
                }
                if has_cs {
                    for arg in has_io.into_iter().rev() {
                        res = Ty::Pi {
                            name: None,
                            implicit: true,
                            quantity: Quantity::Zero,
                            dom: Box::new(Ty::app(Ty::con("HasIO"), arg)),
                            cod: Box::new(res),
                        };
                    }
                }
                res
            }
            (Some("->"), Some(rest)) => {
                let dom = self.read_node_bound(e, t, depth, bound);
                let cod = self.read_te(rest, t, constraints, depth, bound);
                Ty::arrow(dom, cod)
            }
            _ => self.read_node_bound(e, t, depth, bound),
        }
    }

    /// `C a` or `(C a, D b)` before `=>`.
    pub(super) fn read_constraints_expr(&mut self, e: &CstNode, t: &Tables) -> Vec<Constraint> {
        self.read_constraints_expr_bound(e, t, &BTreeSet::new())
    }

    fn read_constraints_expr_bound(
        &mut self,
        e: &CstNode,
        t: &Tables,
        bound: &BTreeSet<String>,
    ) -> Vec<Constraint> {
        self.read_constraints_ex(e, t, 0, bound).0
    }

    fn read_constraints_ex(
        &mut self,
        e: &CstNode,
        t: &Tables,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> (Vec<Constraint>, Vec<Ty>, Vec<(Quantity, Ty)>) {
        let Some(ae) = single_app_expr(e) else {
            let nty = self.read_node_bound(e, t, depth, bound);
            let non_iface = if matches!(nty, Ty::Undetermined) {
                Vec::new()
            } else {
                vec![(Quantity::Many, nty)]
            };
            return (Vec::new(), Vec::new(), non_iface);
        };
        self.read_constraints_app_expr_ex(ae, t, depth, bound)
    }

    fn push_constraint_item(
        &mut self,
        node: &CstNode,
        t: &Tables,
        depth: usize,
        bound: &BTreeSet<String>,
        out: &mut (Vec<Constraint>, Vec<Ty>, Vec<(Quantity, Ty)>),
    ) {
        if let Some(c) = self.read_constraint_bound(node, t, bound) {
            out.0.push(c);
        } else if let Some(arg) = self.read_erased_has_io_bound(node, t, bound) {
            out.1.push(arg);
        } else {
            let nty = self.read_node_bound(node, t, depth, bound);
            if !matches!(nty, Ty::Undetermined) {
                out.2.push((Quantity::Many, nty));
            }
        }
    }

    fn read_constraints_app_expr_ex(
        &mut self,
        ae: &CstNode,
        t: &Tables,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> (Vec<Constraint>, Vec<Ty>, Vec<(Quantity, Ty)>) {
        let mut out = (Vec::new(), Vec::new(), Vec::new());
        if ae.child_rule("ArgExpr").is_some() {
            self.push_constraint_item(ae, t, depth, bound, &mut out);
            return out;
        }
        if let Some(be) = ae
            .child_rule("SimpleExpr")
            .and_then(|s| s.child_rule("SimplerExpr"))
            .and_then(|s| s.child_rule("BracketedExpr"))
        {
            let mut tes: Vec<&CstNode> = be.child_rules("TypeExpr");
            if let Some(net) = be
                .child_rule("Tuple")
                .and_then(|t| t.child_rule("NonEmptyTuple"))
            {
                tes.extend(net.child_rules("TypeExpr"));
            }
            if !tes.is_empty() {
                for te in tes {
                    if let Some(sub_e) = te.child_rule("Expr")
                        && let Some(node) = single_app_expr(sub_e)
                    {
                        self.push_constraint_item(node, t, depth, bound, &mut out);
                    } else {
                        let nty = self.read_te(te, t, &mut None, depth, bound);
                        if !matches!(nty, Ty::Undetermined) {
                            out.2.push((Quantity::Many, nty));
                        }
                    }
                }
                return out;
            }
        }
        self.push_constraint_item(ae, t, depth, bound, &mut out);
        out
    }

    fn read_erased_has_io_bound(
        &mut self,
        ae: &CstNode,
        t: &Tables,
        bound: &BTreeSet<String>,
    ) -> Option<Ty> {
        let head = ae
            .child_rule("SimpleExpr")
            .and_then(|s| s.find_first("Name"))?;
        if clean_idr_name(head).rsplit('.').next() != Some("HasIO") {
            return None;
        }
        let args = ae.child_rules("ArgExpr");
        if args.len() != 1 {
            return None;
        }
        Some(self.read_node_bound(args[0], t, 0, bound))
    }

    fn read_constraint_bound(
        &mut self,
        ae: &CstNode,
        t: &Tables,
        bound: &BTreeSet<String>,
    ) -> Option<Constraint> {
        let head = ae
            .child_rule("SimpleExpr")
            .and_then(|s| s.find_first("Name"))?;
        let iface = self.lookup_iface(&clean_idr_name(head), t)?;
        let args = ae
            .child_rules("ArgExpr")
            .into_iter()
            .map(|a| self.read_node_bound(a, t, 0, bound))
            .collect();
        Some(Constraint { iface, args })
    }

    fn read_binder(
        &mut self,
        b: &CstNode,
        t: &Tables,
        constraints: &mut Option<&mut Vec<Constraint>>,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        let Some(pi) = b.children.iter().find(|c| !c.is_token) else {
            return Ty::Undetermined;
        };
        if pi.kind == "Forall" {
            let Some(rest) = pi
                .child_rule("TypeExpr")
                .or_else(|| pi.children.iter().rfind(|c| c.kind == "TypeExpr"))
            else {
                return Ty::Undetermined;
            };
            let mut inner_bound = bound.clone();
            let names: Vec<String> = pi
                .child_rules("UserName")
                .into_iter()
                .map(|n| n.collect_text().trim().to_owned())
                .collect();
            for n in &names {
                inner_bound.insert(n.clone());
            }
            let cod = self.read_te(rest, t, constraints, depth, &inner_bound);
            return names.into_iter().rev().fold(cod, |acc, n| Ty::Pi {
                name: (n != "_").then_some(n),
                implicit: true,
                quantity: Quantity::Zero,
                dom: Box::new(Ty::con("Type")),
                cod: Box::new(acc),
            });
        }
        let (mut implicit, auto) = match pi.kind.as_str() {
            "ImplicitPi" | "DefaultImplicitPi" => (true, false),
            "ExplicitPi" => {
                let is_fat = pi
                    .child_rule("BindSymbol")
                    .is_some_and(|bs| bs.collect_text().trim() == "=>");
                (is_fat, is_fat)
            }
            "AutoImplicitPi" => (true, true),
            _ => return Ty::Undetermined,
        };
        let Some(pbl) = pi.child_rule("PiBindListName") else {
            return Ty::Undetermined;
        };
        let Some(rest) = pi
            .child_rule("TypeExpr")
            .or_else(|| pi.children.iter().rfind(|c| c.kind == "TypeExpr"))
        else {
            return Ty::Undetermined;
        };
        let quantity = match pbl
            .child_rule("Multiplicity")
            .map(|m| m.collect_text().trim().to_owned())
            .as_deref()
        {
            Some("0") => Quantity::Zero,
            Some("1") => Quantity::One,
            _ => Quantity::Many,
        };
        let dom_te = pbl.child_rule("TypeExpr");
        if auto && quantity != Quantity::Zero {
            if let (Some(v), Some(dte)) = (constraints.as_deref_mut(), dom_te)
                && let Some(e) = dte.child_rule("Expr")
            {
                let cs = self.read_constraints_expr_bound(e, t, bound);
                if !cs.is_empty() {
                    v.extend(cs);
                    return self.read_te(rest, t, constraints, depth, bound);
                }
            }
            implicit = true;
        }
        let dom = dom_te.map_or(Ty::Undetermined, |d| {
            self.read_te(d, t, &mut None, depth, bound)
        });
        let names: Vec<String> = pbl
            .child_rules("BinderName")
            .into_iter()
            .map(|n| n.collect_text().trim().to_owned())
            .collect();
        let mut inner_bound = bound.clone();
        for n in &names {
            if n != "_" {
                inner_bound.insert(n.clone());
            }
        }
        let cod = self.read_te(rest, t, constraints, depth, &inner_bound);
        names.into_iter().rev().fold(cod, |acc, n| Ty::Pi {
            name: (n != "_").then_some(n),
            implicit,
            quantity,
            dom: Box::new(dom.clone()),
            cod: Box::new(acc),
        })
    }

    pub(super) fn read_node_bound(
        &mut self,
        node: &CstNode,
        t: &Tables,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        if depth > 16 {
            return Ty::Undetermined;
        }
        match node.kind.as_str() {
            "TypeExpr" => self.read_te(node, t, &mut None, depth, bound),
            "Expr" => match node.child_rule("OpExpr") {
                Some(oe) => self.read_node_bound(oe, t, depth, bound),
                None => Ty::Undetermined,
            },
            "OpExpr" => match node.child_rule("OpExprBase") {
                Some(b) => self.read_node_bound(b, t, depth, bound),
                None => Ty::Undetermined,
            },
            "OpExprBase" => {
                let Some(ae) = node.child_rule("AppExpr") else {
                    return Ty::Undetermined;
                };
                let lhs = self.read_node_bound(ae, t, depth, bound);
                let Some(tail) = node.child_rule("OpTail") else {
                    return lhs;
                };
                if tail.has_token("=")
                    && let Some(rhs_node) = tail.child_rule("OpExprBase")
                {
                    let rhs = self.read_node_bound(rhs_node, t, depth, bound);
                    return Ty::apps(Ty::con("Equal"), vec![lhs, rhs]);
                }
                if tail.has_token("$")
                    && let Some(te) = tail.child_rule("TypeExpr")
                {
                    let rhs = self.read_node_bound(te, t, depth, bound);
                    return Ty::app(lhs, rhs);
                }
                match (tail.child_rule("IOperator"), tail.child_rule("Expr")) {
                    (Some(op), Some(e)) => {
                        let raw_op = op.collect_text();
                        let trimmed_raw = raw_op.trim();
                        let stripped = trimmed_raw
                            .strip_prefix('`')
                            .and_then(|s| s.strip_suffix('`'))
                            .unwrap_or(trimmed_raw)
                            .trim()
                            .to_owned();
                        let rhs = self.read_node_bound(e, t, depth, bound);
                        let head = if !bound.contains(&stripped)
                            && let Some((canonical, _)) = self.lookup_type_def(&stripped, t)
                        {
                            Ty::Con(canonical)
                        } else {
                            Ty::Con(trimmed_raw.to_owned())
                        };
                        Ty::apps(head, vec![lhs, rhs])
                    }
                    _ => Ty::Undetermined,
                }
            }
            "AppExpr" => {
                if let Some(le) = node.child_rule("LazyExpr")
                    && matches!(super::lazy_word(le), "Lazy" | "Inf")
                    && let Some(ty) = le.child_rule("SimpleExpr")
                {
                    return super::check::lazy::lazy(self.read_node_bound(ty, t, depth, bound));
                }
                let Some(se) = node.child_rule("SimpleExpr") else {
                    return Ty::Undetermined;
                };
                let mut named_args: Vec<(String, Ty)> = Vec::new();
                let mut args: Vec<&CstNode> = Vec::new();
                for a in node.child_rules("ArgExpr") {
                    if a.child_rule("SimpleExpr").is_some() {
                        args.push(a);
                    } else if let Some(ba) = a.child_rule("BraceArgs")
                        && !ba.collect_text().trim_start().starts_with("@{")
                    {
                        for na in ba.child_rules("NamedArg") {
                            let Some(sna) = na.child_rule("SimpleNamedArg") else {
                                continue;
                            };
                            let pname = sna.collect_text().trim().to_owned();
                            let pty = match na.child_rule("TypeExpr") {
                                Some(te) => self.read_node_bound(te, t, depth + 1, bound),
                                None => Ty::Var(pname.clone()),
                            };
                            named_args.push((pname, pty));
                        }
                    }
                }
                if let Some(nm) = simple_name(se) {
                    let raw = clean_idr_name(nm);
                    if t.keep_type_fns
                        && !bound.contains(&raw)
                        && let Some(head) = self.type_fn_head(&raw, t)
                    {
                        let args = args
                            .iter()
                            .map(|a| self.read_node_bound(a, t, depth + 1, bound))
                            .collect();
                        return Ty::apps(head, args);
                    }
                    if !bound.contains(&raw)
                        && let Some((canonical, _)) = self.lookup_type_def(&raw, t)
                    {
                        let arg_tys: Vec<Ty> = args
                            .iter()
                            .map(|a| self.read_node_bound(a, t, depth + 1, bound))
                            .collect();
                        return Ty::apps(Ty::Con(canonical), arg_tys);
                    }
                    if !bound.contains(&raw) && self.is_resolved_prelude_id(&raw, t) {
                        let arg_tys: Vec<Ty> = args
                            .iter()
                            .map(|a| self.read_node_bound(a, t, depth + 1, bound))
                            .collect();
                        return Ty::apps(Ty::Con(PRELUDE_ID.to_owned()), arg_tys);
                    }
                    let arg_tys: Vec<Ty> = args
                        .iter()
                        .map(|a| self.read_node_bound(a, t, depth, bound))
                        .collect();
                    if !bound.contains(&raw)
                        && let Some(q) = self.lookup_type(&raw, t)
                        && let Some(d) = t.data_defs.get(&q)
                        && !d.implicit_params.is_empty()
                    {
                        return self.prepend_gadt_implicits(t, &q, d, &named_args, arg_tys, bound);
                    }
                    if let Some(q) = self.lookup_type(&raw, t)
                        && let Some(r) = t.records.get(&q)
                        && r.param_implicits.iter().any(|b| *b)
                        && arg_tys.len() < r.params.len()
                    {
                        let explicit_count = r.param_implicits.iter().filter(|b| !**b).count();
                        if arg_tys.len() <= explicit_count {
                            let mut full = Vec::with_capacity(r.params.len());
                            let mut it = arg_tys.into_iter();
                            for is_imp in &r.param_implicits {
                                if *is_imp {
                                    full.push(Ty::Undetermined);
                                } else if let Some(a) = it.next() {
                                    full.push(a);
                                }
                            }
                            return Ty::apps(Ty::Con(q), full);
                        }
                    }
                    if !args.is_empty()
                        && !bound.contains(&raw)
                        && self.lookup_type(&raw, t).is_none()
                        && self.is_known_fn(nm, &raw)
                    {
                        return Ty::apps(Ty::Con(format!("%fn:{raw}")), arg_tys);
                    }
                    let head = self.read_node_bound(se, t, depth, bound);
                    if head == Ty::con("DPair")
                        && let [_, p] = args[..]
                    {
                        let first = arg_tys.into_iter().next().unwrap_or(Ty::Undetermined);
                        return dpair(first, self.read_family(p, t, depth, bound));
                    }
                    return Ty::apps(head, arg_tys);
                }
                let head = self.read_node_bound(se, t, depth, bound);
                let arg_tys = args
                    .iter()
                    .map(|a| self.read_node_bound(a, t, depth, bound))
                    .collect();
                Ty::apps(head, arg_tys)
            }
            "ArgExpr" => match node.child_rule("SimpleExpr") {
                Some(se) => self.read_node_bound(se, t, depth, bound),
                None => Ty::Undetermined,
            },
            "SimpleExpr" => {
                if node.child_rule("PostfixProj").is_some() {
                    return Ty::Undetermined;
                }
                match node.child_rule("SimplerExpr") {
                    Some(s) => self.read_node_bound(s, t, depth, bound),
                    None => Ty::Undetermined,
                }
            }
            "SimplerExpr" => {
                if let Some(a) = node.child_rule("Atom") {
                    return self.read_atom(a, t, depth, bound);
                }
                if let Some(be) = node.child_rule("BracketedExpr") {
                    if be.has_token("**") || be.child_rule("DPairType").is_some() {
                        return self.read_dpair(be, t, depth, bound);
                    }
                    let mut tes: Vec<&CstNode> = be.child_rules("TypeExpr");
                    if let Some(net) = be
                        .child_rule("Tuple")
                        .and_then(|x| x.child_rule("NonEmptyTuple"))
                        .or_else(|| be.child_rule("NonEmptyTuple"))
                    {
                        tes.extend(net.child_rules("TypeExpr"));
                    }
                    if be.child_rule("IOperator").is_some() {
                        return Ty::Undetermined;
                    }
                    let tys: Vec<Ty> = tes
                        .iter()
                        .map(|te| self.read_node_bound(te, t, depth, bound))
                        .collect();
                    return tuple_ty(tys);
                }
                if let Some(list) = super::plain_list(node) {
                    return list.child_rules("Expr").into_iter().rev().fold(
                        Ty::con("Nil"),
                        |tail, item| {
                            let head = self.read_node_bound(item, t, depth + 1, bound);
                            Ty::apps(Ty::con("::"), vec![head, tail])
                        },
                    );
                }
                if let Some(sl) = node.child_rule("StrLit") {
                    let txt = sl.collect_text();
                    let inner = txt
                        .trim()
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or("");
                    return Ty::Lit(Literal::Str(inner.to_owned()));
                }
                Ty::Undetermined
            }
            "Atom" => self.read_atom(node, t, depth, bound),
            _ => Ty::Undetermined,
        }
    }

    fn prepend_gadt_implicits(
        &self,
        t: &Tables,
        q: &str,
        d: &DataInfo,
        named_args: &[(String, Ty)],
        arg_tys: Vec<Ty>,
        bound: &BTreeSet<String>,
    ) -> Ty {
        let in_self_ctor = self.in_gadt_ctor.as_deref() == Some(q);
        let mut full = Vec::with_capacity(d.implicit_params.len() + arg_tys.len());
        for p in &d.implicit_params {
            if let Some((_, ty)) = named_args.iter().find(|(n, _)| n == p) {
                full.push(ty.clone());
            } else if in_self_ctor && !bound.contains(p) {
                full.push(Ty::Var(p.clone()));
            } else if let Some(def_ty) = t.gadt_implicit_defaults.get(&(q.to_owned(), p.clone())) {
                full.push(def_ty.clone());
            } else {
                full.push(Ty::Undetermined);
            }
        }
        full.extend(arg_tys);
        Ty::apps(Ty::Con(q.to_owned()), full)
    }

    fn is_known_fn(&mut self, nm: &CstNode, raw: &str) -> bool {
        if self
            .file_modules
            .iter()
            .any(|m| self.mod_fns.contains_key(&(m.clone(), raw.to_owned())))
        {
            return true;
        }
        matches!(
            self.resolve(nm, raw, &BTreeMap::new()),
            Ok(super::Resolved::Fn { .. })
        )
    }

    fn read_atom(
        &mut self,
        a: &CstNode,
        t: &Tables,
        _depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        if a.has_token("Type") {
            return Ty::con("Type");
        }
        if let Some(c) = a.child_rule("Constant") {
            if let Some(p) = c.child_rule("PrimType") {
                return Ty::Con(p.collect_text().trim().to_owned());
            }
            let txt = c.collect_text();
            if let Ok(i) = super::parse_idr_int(txt.trim()) {
                return Ty::Lit(Literal::Int(i));
            }
            return Ty::Undetermined;
        }
        let Some(nm) = a.child_rule("Name") else {
            return Ty::Undetermined;
        };
        let raw = clean_idr_name(nm);
        let last = raw.rsplit('.').next().unwrap_or(&raw);
        if !bound.contains(&raw)
            && let Some((canonical, _)) = self.lookup_type_def(&raw, t)
        {
            return Ty::Con(canonical);
        }
        if !bound.contains(&raw)
            && let Some((canonical, _)) = self.lookup_type_list_def(&raw, t)
        {
            return Ty::Con(canonical);
        }
        if !bound.contains(&raw) && self.is_resolved_prelude_id(&raw, t) {
            return Ty::Con(PRELUDE_ID.to_owned());
        }
        if !bound.contains(&raw) && raw == "not" {
            return Ty::Con("not".to_owned());
        }
        if last.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && !raw.contains('.') {
            return Ty::Var(raw);
        }
        match self
            .lookup_type(&raw, t)
            .or_else(|| self.lookup_iface(&raw, t))
        {
            Some(q) => Ty::Con(q),
            None => Ty::Con(builtin_type_name(last)),
        }
    }

    /// Resolve a `Type`-returning alias or `List Type` constant in scope to its canonical name.
    fn lookup_def_in_scope(
        &self,
        raw: &str,
        local: &BTreeMap<(ModulePath, String), TypeDef>,
        imported: &BTreeMap<(ModulePath, String), TypeDef>,
        t: &Tables,
        shadowed_by_types: bool,
    ) -> Option<(String, TypeDef)> {
        if let Some((q, name)) = split_qualified(raw) {
            let m = self.qualifier_module(q)?;
            if shadowed_by_types && t.types.contains_key(&(m.clone(), name.to_owned())) {
                return None;
            }
            let key = (m.clone(), name.to_owned());
            let def = local.get(&key).or_else(|| imported.get(&key)).cloned()?;
            return Some((qualified_name(&m, name), def));
        }
        for m in self.cur_ns.ancestors() {
            let key = (m.clone(), raw.to_owned());
            if shadowed_by_types && t.types.contains_key(&key) {
                return None;
            }
            if let Some(d) = local.get(&key) {
                return Some((qualified_name(&m, raw), d.clone()));
            }
        }
        let mut own_hits: Vec<(String, TypeDef)> = Vec::new();
        for m in &self.file_modules {
            let key = (m.clone(), raw.to_owned());
            if let Some(d) = local.get(&key) {
                let canon = qualified_name(m, raw);
                if !own_hits.iter().any(|(c, _)| c == &canon) {
                    own_hits.push((canon, d.clone()));
                }
            }
        }
        if own_hits.len() == 1 {
            return own_hits.into_iter().next();
        }
        if own_hits.len() > 1 {
            return None;
        }
        let mut imp_hits: Vec<(String, TypeDef)> = Vec::new();
        for m in self.unqualified_imported_modules() {
            let key = (m.clone(), raw.to_owned());
            if let Some(d) = imported.get(&key) {
                let canon = qualified_name(&m, raw);
                if !imp_hits.iter().any(|(c, _)| c == &canon) {
                    imp_hits.push((canon, d.clone()));
                }
            }
        }
        (imp_hits.len() == 1)
            .then(|| imp_hits.into_iter().next())
            .flatten()
    }

    fn unqualified_imported_modules(&self) -> Vec<ModulePath> {
        let mut modules = self.imports.unqualified.clone();
        let mut extra = Vec::new();
        for m in &modules {
            for p in self.names.modules.keys() {
                if p.0.starts_with(&m.0) && p != m && !modules.contains(p) && !extra.contains(p) {
                    extra.push(p.clone());
                }
            }
        }
        modules.extend(extra);
        modules.retain(|m| !self.file_modules.contains(m));
        modules
    }

    pub(super) fn lookup_type_def(&self, raw: &str, t: &Tables) -> Option<(String, TypeDef)> {
        self.lookup_def_in_scope(raw, &t.type_defs, &t.imported_type_defs, t, true)
    }

    pub(super) fn lookup_type_list_def(&self, raw: &str, t: &Tables) -> Option<(String, TypeDef)> {
        self.lookup_def_in_scope(raw, &t.type_list_defs, &t.imported_type_list_defs, t, true)
    }

    /// True iff `raw` uniquely resolves to the pinned skipped-stdlib `Prelude.id` (ADR 0457).
    fn is_resolved_prelude_id(&self, raw: &str, t: &Tables) -> bool {
        let is_prelude_path = |p: &ModulePath| {
            matches!(p.dotted().as_str(), "Prelude" | "Prelude.Basics")
                && !self.file_modules.contains(p)
                && !self.names.has_module(p)
        };
        if let Some((q, name)) = split_qualified(raw) {
            if name != "id" {
                return false;
            }
            if let Some(m) = self.qualifier_module(q) {
                return is_prelude_path(&m);
            }
            if let Some(m) = self.imports.stdlib_aliases.get(q) {
                return is_prelude_path(m);
            }
            let qp = ModulePath::from_dotted(q);
            return is_prelude_path(&qp);
        }
        if raw != "id" {
            return false;
        }
        // Reject when any input module overrides `Prelude`/`Prelude.Basics`.
        if self
            .file_modules
            .iter()
            .any(|m| matches!(m.dotted().as_str(), "Prelude" | "Prelude.Basics"))
            || self.names.has_module(&ModulePath::from_dotted("Prelude"))
            || self
                .names
                .has_module(&ModulePath::from_dotted("Prelude.Basics"))
        {
            return false;
        }
        // Reject when any declaration in this file defines `id`.
        if self.file_modules.iter().any(|m| {
            let key = (m.clone(), "id".to_owned());
            self.mod_fns.contains_key(&key)
                || self.known_ctors.contains_key(&key)
                || t.types.contains_key(&key)
                || t.type_defs.contains_key(&key)
                || t.type_list_defs.contains_key(&key)
        }) {
            return false;
        }
        // Reject when any unqualified imported module exports `id`.
        !self.unqualified_imported_modules().iter().any(|m| {
            let key = (m.clone(), "id".to_owned());
            t.imported_type_defs.contains_key(&key)
                || t.imported_type_list_defs.contains_key(&key)
                || self
                    .names
                    .names(m)
                    .is_some_and(|ns| ns.iter().any(|n| n.public && n.name == "id"))
        })
    }

    fn is_standard_list_name(&self, raw: &str, t: &Tables) -> bool {
        let is_std_list_path = |p: &ModulePath| {
            matches!(
                p.dotted().as_str(),
                "Prelude" | "Prelude.Basics" | "Data.List"
            ) && !self.file_modules.contains(p)
                && !self.names.has_module(p)
        };
        let shadowed = t
            .types
            .iter()
            .any(|((m, n), q)| n == "List" && (!m.0.is_empty() || q != "List"))
            || t.imported_types.keys().any(|(_, n)| n == "List")
            || t.type_defs.keys().any(|(_, n)| n == "List")
            || t.imported_type_defs.keys().any(|(_, n)| n == "List");
        if let Some((q, name)) = split_qualified(raw) {
            if name != "List" {
                return false;
            }
            if let Some(m) = self.qualifier_module(q) {
                return is_std_list_path(&m);
            }
            if let Some(m) = self.imports.stdlib_aliases.get(q) {
                return is_std_list_path(m);
            }
            return is_std_list_path(&ModulePath::from_dotted(q));
        }
        raw == "List" && !shadowed
    }

    fn is_standard_list_type_claim(&mut self, claim_te: &CstNode, t: &Tables) -> bool {
        if claim_te.child_rule("Binder").is_some() || claim_te.child_rule("BindSymbol").is_some() {
            return false;
        }
        let Some(expr) = claim_te.child_rule("Expr") else {
            return false;
        };
        let Some(ae) = single_app_expr(expr) else {
            return false;
        };
        let Some(se) = ae.child_rule("SimpleExpr") else {
            return false;
        };
        let Some(nm) = simple_name(se) else {
            return false;
        };
        let raw_head = clean_idr_name(nm);
        if !self.is_standard_list_name(&raw_head, t) {
            return false;
        }
        let args = ae.child_rules("ArgExpr");
        let [arg] = args.as_slice() else {
            return false;
        };
        let arg_ty = self.read_node_bound(arg, t, 0, &BTreeSet::new());
        arg_ty == Ty::Con("Type".to_owned())
    }

    fn is_valid_closed_type_elem(&self, ty: &Ty, t: &Tables) -> bool {
        let is_known_type_con = |c: &str| {
            matches!(
                c,
                "Type"
                    | "Int"
                    | "Int8"
                    | "Int16"
                    | "Int32"
                    | "Int64"
                    | "Bits8"
                    | "Bits16"
                    | "Bits32"
                    | "Bits64"
                    | "Integer"
                    | "Nat"
                    | "Double"
                    | "Char"
                    | "String"
                    | "Bool"
                    | "Unit"
                    | "Void"
                    | "IO"
                    | "List"
                    | "List1"
                    | "Maybe"
                    | "Either"
                    | "Pair"
                    | "DPair"
                    | "Dec"
                    | "Equal"
                    | "Exists"
                    | "Subset"
                    | "Fin"
                    | "LTE"
                    | "SnocList"
                    | "Reflects"
                    | "Ordering"
                    | "File"
                    | "IORes"
                    | "Identity"
                    | "Prec"
                    | "Lazy"
                    | "Inf"
            ) || c == PRELUDE_ID
                || t.data_defs.contains_key(c)
                || t.records.contains_key(c)
                || t.ifaces.contains_key(c)
                || t.types.values().any(|q| q == c)
                || t.imported_types.values().any(|q| q == c)
                || t.lookup_type_def_by_canonical(c).is_some()
                || t.lookup_type_list_def_by_canonical(c).is_some()
        };
        fn check_closed_ty(
            ty: &Ty,
            allow_lit_or_idx: bool,
            is_known_type_con: &dyn Fn(&str) -> bool,
        ) -> bool {
            match ty {
                Ty::Undetermined | Ty::Meta(_) | Ty::Var(_) => false,
                Ty::Lit(_) => allow_lit_or_idx,
                Ty::Con(c) => is_known_type_con(c) || allow_lit_or_idx,
                Ty::App(f, a) => {
                    let (head, args) = ty.spine();
                    let Ty::Con(c) = head else {
                        return false;
                    };
                    let _ = (f, a);
                    is_known_type_con(c)
                        && args
                            .iter()
                            .all(|arg| check_closed_ty(arg, true, is_known_type_con))
                }
                Ty::Pi { dom, cod, .. } => {
                    check_closed_ty(dom, false, is_known_type_con)
                        && check_closed_ty(cod, false, is_known_type_con)
                }
            }
        }
        check_closed_ty(ty, false, &is_known_type_con)
    }

    fn read_closed_type_elem(&mut self, node: &CstNode, t: &Tables) -> Option<Ty> {
        if node.find_first("Hole").is_some()
            || node.find_first("Underscore").is_some()
            || node.find_first("Search").is_some()
            || node.find_first("Let").is_some()
            || node.find_first("Case").is_some()
            || node.find_first("If").is_some()
            || node.find_first("DoBlock").is_some()
            || node.find_first("Lam").is_some()
            || node.find_first("PostfixProj").is_some()
        {
            return None;
        }
        let trimmed = node.collect_text();
        if trimmed.trim() == "_" || trimmed.trim().starts_with('?') {
            return None;
        }
        let ty = self.read_node_bound(node, t, 0, &BTreeSet::new());
        self.is_valid_closed_type_elem(&ty, t).then_some(ty)
    }

    fn read_closed_type_list(&mut self, node: &CstNode, t: &Tables, depth: usize) -> Option<Ty> {
        if depth > MAX_TYPE_LIST_DEPTH {
            return None;
        }
        match node.kind.as_str() {
            "TypeExpr" => {
                if node.child_rule("Binder").is_some() || node.child_rule("BindSymbol").is_some() {
                    return None;
                }
                self.read_closed_type_list(node.child_rule("Expr")?, t, depth + 1)
            }
            "Expr" => {
                if node.child_rule("Let").is_some() || node.child_rule("Rewrite").is_some() {
                    return None;
                }
                self.read_closed_type_list(node.child_rule("OpExpr")?, t, depth + 1)
            }
            "OpExpr" => self.read_closed_type_list(node.child_rule("OpExprBase")?, t, depth + 1),
            "OpExprBase" => {
                let ae = node.child_rule("AppExpr")?;
                let Some(tail) = node.child_rule("OpTail") else {
                    return self.read_closed_type_list(ae, t, depth + 1);
                };
                let op = tail.child_rule("IOperator")?.collect_text();
                if op.trim() != "::" {
                    return None;
                }
                let head = self.read_closed_type_elem(ae, t)?;
                let rest = self.read_closed_type_list(tail.child_rule("Expr")?, t, depth + 1)?;
                Some(Ty::apps(Ty::con("::"), vec![head, rest]))
            }
            "AppExpr" => {
                let se = node.child_rule("SimpleExpr")?;
                let args = node.child_rules("ArgExpr");
                if args.is_empty() {
                    return self.read_closed_type_list(se, t, depth + 1);
                }
                let nm = simple_name(se)?;
                let raw = clean_idr_name(nm);
                if raw == "Cons" && args.len() == 2 {
                    let head = self.read_closed_type_elem(args[0], t)?;
                    let rest = self.read_closed_type_list(args[1], t, depth + 1)?;
                    return Some(Ty::apps(Ty::con("::"), vec![head, rest]));
                }
                None
            }
            "ArgExpr" => self.read_closed_type_list(node.child_rule("SimpleExpr")?, t, depth + 1),
            "SimpleExpr" => {
                if node.child_rule("PostfixProj").is_some() {
                    return None;
                }
                self.read_closed_type_list(node.child_rule("SimplerExpr")?, t, depth + 1)
            }
            "SimplerExpr" => {
                if let Some(list) = super::plain_list(node) {
                    let mut acc = Ty::con("Nil");
                    for item in list.child_rules("Expr").into_iter().rev() {
                        let head = self.read_closed_type_elem(item, t)?;
                        acc = Ty::apps(Ty::con("::"), vec![head, acc]);
                    }
                    return Some(acc);
                }
                if let Some(be) = node.child_rule("BracketedExpr") {
                    if be.has_token("**")
                        || be.child_rule("DPairType").is_some()
                        || be.child_rule("IOperator").is_some()
                        || be
                            .child_rule("Tuple")
                            .and_then(|x| x.child_rule("NonEmptyTuple"))
                            .is_some()
                        || be.child_rule("NonEmptyTuple").is_some()
                    {
                        return None;
                    }
                    let tes = be.child_rules("TypeExpr");
                    return (tes.len() == 1)
                        .then(|| self.read_closed_type_list(tes[0], t, depth + 1))
                        .flatten();
                }
                if let Some(nm) = node.child_rule("Atom").and_then(|a| a.child_rule("Name")) {
                    let raw = clean_idr_name(nm);
                    if raw == "Nil" || raw == "Prelude.Nil" || raw == "Prelude.Basics.Nil" {
                        return Some(Ty::con("Nil"));
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// One step of unfolding: a one-clause definition whose result, with the arguments
    /// substituted, is a constructor application. Anything else is undetermined.
    pub(super) fn unfold_type_def(
        &mut self,
        def: &TypeDef,
        args: Vec<Ty>,
        t: &Tables,
        depth: usize,
    ) -> Ty {
        if args.len() != def.params.len() {
            return Ty::Undetermined;
        }
        let ty = if let Some(bty) = &def.body_ty {
            bty.clone()
        } else {
            let Some(body) = &def.body else {
                return Ty::Undetermined;
            };
            let saved = std::mem::replace(&mut self.cur_ns, def.ns.clone());
            let bset: BTreeSet<String> = def.params.iter().cloned().collect();
            let ty = self.read_node_bound(body, t, depth + 1, &bset);
            self.cur_ns = saved;
            ty
        };
        let map: BTreeMap<String, Ty> = def.params.iter().cloned().zip(args).collect();
        let ty = ty.subst_vars(&map);
        match ty.spine().0 {
            Ty::Con(_) => ty,
            _ => Ty::Undetermined,
        }
    }
}

/// The start of the name of a type variable of a constructor that its result does not show.
pub(super) const HIDDEN_VAR: &str = "%hidden:";

/// The type of a constructor, where the type variables that the result does not show have
/// `HIDDEN_VAR` in their name: nothing tells the type that such a variable stands for.
fn mark_hidden(ty: &Ty) -> Ty {
    let mut vars = Vec::new();
    ty.free_vars(&mut vars);
    let mut shown = Vec::new();
    explicit_doms_and_result(ty).1.free_vars(&mut shown);
    let map = vars
        .into_iter()
        .filter(|v| !shown.contains(v))
        .map(|v| (v.clone(), Ty::Var(format!("{HIDDEN_VAR}{v}"))))
        .collect();
    ty.subst_vars(&map)
}

/// `A.B` + `T` -> `A.B.T`.
pub(super) fn qualified_name(ns: &ModulePath, name: &str) -> String {
    if ns.0.is_empty() {
        name.to_owned()
    } else {
        format!("{}.{name}", ns.dotted())
    }
}

/// Builtin type names written differently in the source.
fn explicit_doms_and_result(mut t: &Ty) -> (Vec<Ty>, &Ty) {
    let mut doms = Vec::new();
    while let Ty::Pi {
        implicit,
        quantity,
        dom,
        cod,
        ..
    } = t
    {
        if !implicit && *quantity != Quantity::Zero {
            doms.push((**dom).clone());
        }
        t = cod;
    }
    (doms, t)
}

fn builtin_type_name(n: &str) -> String {
    match n {
        "Unit" => "Unit".to_owned(),
        other => other.to_owned(),
    }
}

/// Puts the qualified name for each type of `names` in `ty`. The names that stand for more than one
/// type have none.
fn qualify(ty: &mut Ty, names: &BTreeMap<&str, Option<&str>>) {
    match ty {
        Ty::Con(c) => {
            if let Some(Some(symbol)) = names.get(c.as_str()) {
                (*symbol).clone_into(c);
            }
        }
        Ty::App(a, b) | Ty::Pi { dom: a, cod: b, .. } => {
            qualify(a, names);
            qualify(b, names);
        }
        _ => {}
    }
}

/// `()` is `Unit`; `(a, b, c)` is `Pair a (Pair b c)`.
pub(super) fn tuple_ty(mut tys: Vec<Ty>) -> Ty {
    match tys.len() {
        0 => Ty::con("Unit"),
        1 => tys.pop().unwrap_or(Ty::Undetermined),
        _ => {
            let last = tys.pop().unwrap_or(Ty::Undetermined);
            tys.into_iter()
                .rev()
                .fold(last, |acc, a| Ty::apps(Ty::con("Pair"), vec![a, acc]))
        }
    }
}

fn returns_type(te: &CstNode) -> bool {
    let mut cur = te;
    loop {
        if let Some(b) = cur.child_rule("Binder") {
            let Some(pi) = b.children.iter().find(|c| !c.is_token) else {
                return false;
            };
            if !matches!(
                pi.kind.as_str(),
                "Forall" | "ImplicitPi" | "DefaultImplicitPi" | "ExplicitPi" | "AutoImplicitPi"
            ) {
                return false;
            }
            let Some(rest) = pi
                .child_rule("TypeExpr")
                .or_else(|| pi.children.iter().rfind(|c| c.kind == "TypeExpr"))
            else {
                return false;
            };
            cur = rest;
            continue;
        }
        if cur.child_rule("BindSymbol").is_some()
            && let Some(rest) = cur.child_rule("TypeExpr")
        {
            cur = rest;
            continue;
        }
        let inner = super::check::lazy::core(cur);
        if !std::ptr::eq(inner, cur) {
            cur = inner;
            continue;
        }
        if cur.child_rule("PostfixProj").is_some() {
            return false;
        }
        let Some(sre) = cur.child_rule("SimplerExpr") else {
            return false;
        };
        return sre.child_rule("Atom").is_some_and(|a| a.has_token("Type"));
    }
}

fn looks_like_list_type(te: &CstNode) -> bool {
    let txt = te.collect_text();
    let trimmed = txt.trim();
    !trimmed.contains("->") && !trimmed.contains("=>") && trimmed.ends_with("Type")
}

fn type_def_of(defs: &[&CstNode], ns: &ModulePath) -> TypeDef {
    let none = TypeDef {
        params: Vec::new(),
        body: None,
        body_ty: None,
        ns: ns.clone(),
    };
    let [def] = defs else {
        return none;
    };
    let Some(ca) = def.child_rule("ClauseAt") else {
        return none;
    };
    let Some(ae) = ca
        .child_rule("OpExpr")
        .and_then(|o| o.child_rule("OpExprBase"))
        .and_then(|o| o.child_rule("AppExpr"))
    else {
        return none;
    };
    let mut params = Vec::new();
    for (i, a) in ae.child_rules("ArgExpr").into_iter().enumerate() {
        let txt = a.collect_text().trim().to_owned();
        if txt == "_" {
            params.push(format!("%wild{i}"));
            continue;
        }
        if !txt.starts_with(|c: char| c.is_ascii_lowercase()) || txt.contains(' ') {
            return none;
        }
        params.push(txt);
    }
    let Some(body) = ca
        .child_rule("ParseRHS")
        .filter(|r| r.child_rule("WhereBlock").is_none())
        .and_then(|r| r.child_rule("TypeExpr"))
    else {
        return none;
    };
    TypeDef {
        params,
        body: Some(body.clone()),
        body_ty: None,
        ns: ns.clone(),
    }
}

fn single_app_expr(e: &CstNode) -> Option<&CstNode> {
    let oeb = e.child_rule("OpExpr")?.child_rule("OpExprBase")?;
    if oeb.child_rule("OpTail").is_some() {
        return None;
    }
    oeb.child_rule("AppExpr")
}

/// The name of a `SimpleExpr` that is a plain name.
pub(super) fn simple_name(se: &CstNode) -> Option<&CstNode> {
    if se.child_rule("PostfixProj").is_some() {
        return None;
    }
    se.child_rule("SimplerExpr")?
        .child_rule("Atom")?
        .child_rule("Name")
}
