//! What the name of a constructor or the fields of a record mean, without types (ADR 0311).
//!
//! Every type constructor with one name and number of arguments has one tag, and so has every
//! record type with one set of fields: the tag says enough, whatever the type is.

use super::{
    ExceptionDef, LowerCtx, ModRef, RECORD_CTOR, TAG_CONS, TAG_NIL, TAG_NONE, TAG_SOME,
    builtin_ctors, only_rule,
};
use crate::externs;
use crate::stdlib;
use mimoid_lang_common::ir::ctor_hash;
use mimoid_lang_common::labels::{LabelType, Space};
use mimoid_lang_common::names::{
    ModuleEntry, ModulePath, NameEnv, NameKind, qualified_symbol, symbol_part,
};
use mimoid_lang_common::peghs::{CstNode, unresolved_name};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// More type names in a row than this are a cycle.
const HOPS_MAX: usize = 32;

/// The symbol, tag and number of arguments of a constructor.
pub(super) type Ctor = (String, u32, usize);

/// The symbol and the tag of the type constructor `name` with `arity` arguments.
pub(crate) fn variant(name: &str, arity: usize) -> (String, u32) {
    let fixed = match (name, arity) {
        ("None", 0) => Some(("None", TAG_NONE)),
        ("Some", 1) => Some(("Some", TAG_SOME)),
        ("[]", 0) => Some(("Nil", TAG_NIL)),
        ("::", 2) => Some(("_Cons", TAG_CONS)),
        _ => None,
    };
    if let Some((symbol, tag)) = fixed {
        return (symbol.to_owned(), tag);
    }
    // An exception of the compiler is the same constructor.
    if let Some((symbol, tag, _)) = externs::predef_exception(name).filter(|e| e.2 == arity) {
        return (symbol, tag);
    }
    let symbol = format!("{}_{arity}", symbol_part(name));
    let tag = ctor_hash(&symbol);
    (symbol, tag)
}

/// The symbol and the tag of a record with `fields`, which are in the order of their names.
pub(crate) fn record(fields: &[String]) -> (String, u32) {
    let parts: Vec<String> = fields
        .iter()
        .map(|f| symbol_part(f))
        .map(|p| format!("{}{p}", p.len()))
        .collect();
    let symbol = format!("{RECORD_CTOR}{}", parts.join("_"));
    let tag = ctor_hash(&symbol);
    (symbol, tag)
}

/// What the place of a constructor says about it.
#[derive(Debug, Clone)]
pub(super) enum Want {
    Exception,
    Type(Vec<String>),
}

/// The arguments of a constructor as they are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    None,
    One,
    /// A tuple of this many parts.
    Tuple(usize),
    /// The pattern `C _`.
    Any,
}

impl Written {
    fn of(arg: Option<&CstNode>) -> Self {
        let Some(arg) = arg else {
            return Self::None;
        };
        let text = arg.collect_text();
        if text.trim_matches(|c: char| c.is_whitespace() || "()".contains(c)) == "_" {
            return Self::Any;
        }
        tuple_len(arg).map_or(Self::One, Self::Tuple)
    }

    fn fits(self, arity: usize) -> bool {
        match self {
            Self::None => arity == 0,
            Self::One => arity == 1,
            Self::Tuple(n) => arity == n || arity == 1,
            Self::Any => arity > 0,
        }
    }
}

/// What `node`, an expression or a pattern, holds apart from parentheses.
fn inside(node: &CstNode) -> Option<&CstNode> {
    let lacks = |kinds: &[&str]| kinds.iter().all(|k| node.child_rule(k).is_none());
    match node.kind.as_str() {
        "SimpleAtom" if node.child_rule("SeqExpr").is_some() => node
            .child_rule("SeqExpr")
            .filter(|_| lacks(&["TypeConstraint", "ModLongident", "PrefixOpTok", "Bang"])),
        "SimplePattern" if node.child_rule("Pattern").is_some() => node
            .child_rule("Pattern")
            .filter(|_| lacks(&["CoreType", "ModLongident"])),
        "SeqExpr" if node.child_rule("SeqExpr").is_some() => None,
        "SeqExpr" => node.child_rule("Expr"),
        _ => only_rule(node),
    }
}

/// The number of parts of `node` when it is a tuple.
fn tuple_len(node: &CstNode) -> Option<usize> {
    let mut node = node;
    loop {
        let parts = match node.kind.as_str() {
            "TupleExpr" => node.child_rules("TupleElem").len(),
            "PatTuple" => node.child_rules("PatTupleElem").len(),
            _ => 0,
        };
        if parts > 1 {
            return Some(parts);
        }
        node = inside(node)?;
    }
}

/// The constructor that the expression `node` applies.
fn made_in(node: &CstNode) -> Option<&CstNode> {
    let mut node = node;
    loop {
        if let Some(cl) = node.child_rule("ConstrLongident") {
            return Some(cl);
        }
        node = inside(node)?;
    }
}

/// The constructors that a value of the pattern `node` may have.
fn matched_in<'a>(node: &'a CstNode, out: &mut Vec<&'a CstNode>) {
    if let Some(cl) = node.child_rule("ConstrLongident") {
        out.push(cl);
        return;
    }
    let is_whole = match node.kind.as_str() {
        "PatTuple" => node.child_rules("PatTupleElem").is_empty(),
        "PatCons" => node.child_rule("PatCons").is_none(),
        _ => true,
    };
    if is_whole {
        for kind in ["Pattern", "PatTuple", "PatCons", "PatGen", "SimplePattern"] {
            for part in node.child_rules(kind) {
                matched_in(part, out);
            }
        }
    }
}

/// The part `(p : t)` that is all of the pattern `node`.
fn typed_pattern(node: &CstNode) -> Option<&CstNode> {
    let mut node = node;
    while node.kind != "SimplePattern" || node.child_rule("CoreType").is_none() {
        node = inside(node)?;
    }
    Some(node)
}

/// The name of the type that the type expression `node` writes, without its parameters: `M.t` of
/// `(int, 'a) M.t`.
fn named_type(node: &CstNode) -> Option<Vec<String>> {
    if node.kind == "AtomicType"
        && let Some(name) = node.child_rule("TypeLongident")
    {
        let text = name.collect_text();
        return Some(text.split('.').map(|p| p.trim().to_owned()).collect());
    }
    let mut parts = node
        .children
        .iter()
        .filter(|c| !c.is_token && !matches!(c.kind.as_str(), "LP" | "RP" | "Attribute"));
    let part = parts.next()?;
    // `->` and `*` are more parts.
    if parts.next().is_some() {
        return None;
    }
    named_type(part)
}

/// An exception, or a constructor that `+=` adds, that a module declares.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Declared {
    module: ModulePath,
    name: String,
    arity: usize,
    symbol: String,
}

fn declared_exceptions(entry: &ModuleEntry) -> impl Iterator<Item = Declared> + '_ {
    entry.names.iter().filter_map(|n| match n.kind {
        // `exception X = Y` exports the symbol of `Y`.
        NameKind::Constructor { arity, .. }
            if n.symbol == qualified_symbol(&entry.path, &n.name) =>
        {
            Some(Declared {
                module: entry.path.clone(),
                name: n.name.clone(),
                arity,
                symbol: n.symbol.clone(),
            })
        }
        _ => None,
    })
}

/// Who sees a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    Input,
    /// The signature of a library module shows it.
    Library,
    /// Only the code of the library names it.
    Hidden,
}

/// A constructor of a type.
#[derive(Debug, Clone)]
pub(super) struct Variant {
    pub(super) module: ModulePath,
    pub(super) of: String,
    pub(super) arity: usize,
    /// The type of the only argument.
    pub(super) shape: LabelType,
    pub(super) seen: Seen,
}

impl Variant {
    /// The key of the constructor `name` in the entry of its module.
    pub(super) fn key(&self, name: &str, space: Space) -> String {
        space.key(&format!("{name} {} {}", self.of, self.arity))
    }
}

pub(super) type Variants = BTreeMap<String, Vec<Variant>>;

/// Add the constructors that the keys of `entry` list.
fn add_variants(entry: &ModuleEntry, is_library: bool, out: &mut Variants) {
    let prefix = Space::Constructor.key("");
    for (key, shape) in &entry.labels {
        let Some(rest) = key.strip_prefix(&prefix) else {
            continue;
        };
        let parts: Vec<&str> = rest.split(' ').collect();
        let [name, of, arity] = parts.as_slice() else {
            continue;
        };
        let seen = match is_library {
            false => Seen::Input,
            true if entry.labels.contains_key(&Space::Exposed.key(rest)) => Seen::Library,
            true => Seen::Hidden,
        };
        if let Ok(arity) = arity.parse() {
            out.entry((*name).to_owned()).or_default().push(Variant {
                module: entry.path.clone(),
                of: (*of).to_owned(),
                arity,
                shape: shape.clone(),
                seen,
            });
        }
    }
}

/// The keys of the fields of `entry` that hold a cell.
fn cells(entry: &ModuleEntry) -> impl Iterator<Item = &String> {
    let prefix = Space::Cell.key("");
    entry.labels.keys().filter(move |k| k.starts_with(&prefix))
}

/// The symbols and the tags of the records of `entry`.
fn declared_records(entry: &ModuleEntry) -> BTreeSet<(String, u32)> {
    let mut types: BTreeMap<(usize, &str), Vec<String>> = BTreeMap::new();
    for n in &entry.names {
        if let NameKind::Field { decl, arity, .. } = n.kind
            && arity > 0
        {
            let fields = types.entry((decl, &n.symbol)).or_default();
            fields.push(n.name.clone());
        }
    }
    types
        .into_values()
        .map(|mut fields| {
            fields.sort();
            fields.dedup();
            record(&fields)
        })
        .collect()
}

/// The names of the whole standard library.
#[derive(Default)]
struct Library {
    exceptions: BTreeSet<Declared>,
    variants: Variants,
    cells: BTreeSet<String>,
    /// The modules that declare a type with each tag.
    modules: BTreeMap<u32, BTreeSet<usize>>,
    tags: Vec<(u32, String)>,
}

fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let mut out = Library::default();
        for (name, arity, of) in [
            ("None", 0, "option"),
            ("Some", 1, "option"),
            ("[]", 0, "list"),
            ("::", 2, "list"),
        ] {
            out.variants.insert(
                name.to_owned(),
                vec![Variant {
                    module: ModulePath(vec![stdlib::STDLIB.to_owned()]),
                    of: of.to_owned(),
                    arity,
                    shape: LabelType::Var,
                    seen: Seen::Library,
                }],
            );
        }
        for i in 0..stdlib::EMBEDDED.len() {
            let Ok(meta) = stdlib::meta(i) else {
                continue;
            };
            for entry in &meta.iface.modules {
                out.exceptions.extend(declared_exceptions(entry));
                out.cells.extend(cells(entry).cloned());
                let mut own = Variants::new();
                add_variants(entry, true, &mut own);
                for (symbol, tag) in keys_of(&own).chain(declared_records(entry)) {
                    out.modules.entry(tag).or_default().insert(i);
                    out.tags.push((tag, symbol));
                }
                for (name, all) in own {
                    out.variants.entry(name).or_default().extend(all);
                }
            }
        }
        out
    })
}

/// The symbols and the tags of `variants`.
fn keys_of(variants: &Variants) -> impl Iterator<Item = (String, u32)> + '_ {
    variants
        .iter()
        .flat_map(|(name, all)| all.iter().map(|v| variant(name, v.arity)))
}

/// The library modules that declare a type with a constructor of the tag `tag`.
pub(crate) fn library_modules(tag: u32) -> impl Iterator<Item = usize> {
    library().modules.get(&tag).into_iter().flatten().copied()
}

/// What the names of all inputs say together.
#[derive(Default)]
pub(super) struct Program {
    /// The type constructors that are the same as an exception, by the symbol of the exception.
    shared: BTreeMap<String, (String, u32)>,
    /// The tags of the exceptions in `shared`, and of those of the compiler.
    sharing: BTreeSet<u32>,
    variants: Variants,
    /// The keys of the fields that hold a cell.
    cells: BTreeSet<String>,
    /// The symbol that has each tag.
    tags: RefCell<BTreeMap<u32, String>>,
    collision: RefCell<Option<String>>,
}

impl Program {
    /// `inputs` has the names of the inputs, without those of the library.
    pub(super) fn new(inputs: &NameEnv) -> Self {
        let library = library();
        let mut out = Self::default();
        for (name, arity) in externs::PREDEF_EXCEPTIONS {
            out.sharing.insert(variant(name, *arity).1);
        }
        for (symbol, (tag, _)) in builtin_ctors().ctors {
            out.note(tag, &symbol);
        }
        for (tag, symbol) in &library.tags {
            out.note(*tag, symbol);
        }
        for entry in inputs.modules.values() {
            add_variants(entry, false, &mut out.variants);
            out.cells.extend(cells(entry).cloned());
            for (symbol, tag) in declared_records(entry) {
                out.note(tag, &symbol);
            }
        }
        for (symbol, tag) in keys_of(&out.variants) {
            out.note(tag, &symbol);
        }
        // A module of an input hides that of the library.
        let of_library: BTreeSet<Declared> = library
            .exceptions
            .iter()
            .filter(|e| !inputs.has_module(&e.module))
            .cloned()
            .collect();
        let of_inputs = inputs.modules.values().flat_map(declared_exceptions);
        let of_inputs: BTreeSet<Declared> = of_inputs.collect();
        let names_of_library: BTreeSet<(String, usize)> = of_library
            .iter()
            .map(|e| (e.name.clone(), e.arity))
            .collect();
        let none = BTreeSet::new();
        for (group, taken) in [(&of_library, &none), (&of_inputs, &names_of_library)] {
            let mut alike: BTreeMap<(&str, usize), Vec<&Declared>> = BTreeMap::new();
            for e in group {
                alike.entry((&e.name, e.arity)).or_default().push(e);
            }
            for ((name, arity), found) in alike {
                let (symbol, tag) = variant(name, arity);
                let is_only = found.len() == 1 && !taken.contains(&(name.to_owned(), arity));
                if is_only && out.sharing.insert(tag) {
                    out.note(tag, &symbol);
                    let own = found[0].symbol.clone();
                    out.shared.insert(own, (symbol, tag));
                } else {
                    for e in found {
                        out.note(ctor_hash(&e.symbol), &e.symbol);
                    }
                }
            }
        }
        out
    }

    /// Keep that `symbol` has the tag `tag`: no other one may have it.
    fn note(&self, tag: u32, symbol: &str) {
        let mut tags = self.tags.borrow_mut();
        let known = tags.entry(tag).or_insert_with(|| symbol.to_owned());
        if known != symbol {
            let text = format!("1:1: `{known}` and `{symbol}` have the same tag; rename one");
            self.collision.borrow_mut().get_or_insert(text);
        }
    }

    pub(super) fn collision(&self) -> Option<String> {
        self.collision.borrow().clone()
    }

    fn exception(&self, symbol: &str) -> (String, u32) {
        let shared = self.shared.get(symbol).cloned();
        shared.unwrap_or_else(|| (symbol.to_owned(), ctor_hash(symbol)))
    }
}

impl LowerCtx {
    pub(super) fn program(&self) -> &Program {
        self.program.get_or_init(|| Program::new(&self.env))
    }

    /// The constructor of the exception `symbol`. While the names of a file are collected, the
    /// other files are not known, so it is that of the declaration.
    fn exception_ctor(&self, symbol: &str, arity: usize) -> Ctor {
        let (symbol, tag) = if self.is_collecting() {
            (symbol.to_owned(), ctor_hash(symbol))
        } else {
            self.program().exception(symbol)
        };
        (symbol, tag, arity)
    }

    /// The symbol in the values of the exception that the declaration at `at` names `symbol`.
    pub(super) fn exception_symbol(&self, symbol: &str) -> String {
        self.program().exception(symbol).0
    }

    /// Whether `field` of the record `ctor` holds a cell: it is `mutable` in some type.
    pub(super) fn is_cell(&self, ctor: &str, field: &str) -> bool {
        if self.is_collecting() {
            return false;
        }
        let key = cell_key(ctor, field);
        library().cells.contains(&key) || self.program().cells.contains(&key)
    }

    /// Register a constructor of a type and return its symbol and tag.
    pub(super) fn register_variant(&mut self, name: &str, arity: usize) -> (String, u32) {
        let (symbol, tag) = variant(name, arity);
        self.ctors.register_fixed(symbol.clone(), tag, arity);
        if !self.is_collecting() {
            self.program().note(tag, &symbol);
        }
        (symbol, tag)
    }

    pub(super) fn register_record(&mut self, fields: &[String]) -> (String, u32) {
        let (symbol, tag) = record(fields);
        self.ctors.register_fixed(symbol.clone(), tag, fields.len());
        if !self.is_collecting() {
            self.program().note(tag, &symbol);
        }
        (symbol, tag)
    }

    /// Register the exception `name` that the item at `at` declares. One in an expression
    /// (`local`) and one whose name the module has already have a symbol of their own.
    pub(super) fn register_exception(&mut self, name: &str, arity: usize, at: usize, local: bool) {
        let is_same = |e: &ExceptionDef| e.name == name && e.home == self.module_path;
        let known = self.exceptions.iter().find(|e| is_same(e) && e.at == at);
        if known.is_some() && !local {
            return;
        }
        let symbol = if local || self.exceptions.iter().any(is_same) {
            self.top_sym(&again(name, at))
        } else {
            self.top_sym(name)
        };
        self.push_exception(name, symbol, arity, at, local);
    }

    pub(super) fn push_exception(
        &mut self,
        name: &str,
        symbol: String,
        arity: usize,
        at: usize,
        local: bool,
    ) {
        let ctor = self.exception_ctor(&symbol, arity);
        self.ctors.register_fixed(ctor.0.clone(), ctor.1, arity);
        if !self.is_collecting() {
            self.program().note(ctor.1, &ctor.0);
        }
        let def = ExceptionDef {
            name: name.to_owned(),
            symbol,
            arity,
            at,
            home: self.module_path.clone(),
        };
        if local {
            self.local_exceptions.push((self.opens.len(), def));
        } else {
            self.exceptions.push(def);
        }
    }

    /// The symbol and the number of arguments of the exception that `target` names in the
    /// declaration `exception X = <target>`.
    pub(super) fn exception_of_alias(&self, target: &str) -> Option<(String, usize)> {
        let own = self.exceptions.iter().rev();
        own.filter(|e| e.home == self.module_path)
            .find(|e| e.name == target)
            .map(|e| (e.symbol.clone(), e.arity))
            .or_else(|| externs::predef_exception(target).map(|e| (e.0, e.2)))
    }

    /// The latest exception that `path` names where this context is.
    fn exception_named(&self, path: &[String]) -> Option<Ctor> {
        let (name, qual) = path.split_last()?;
        let of = |e: &ExceptionDef| (e.symbol.clone(), e.arity);
        let is_ctor = |k: &NameKind| matches!(k, NameKind::Constructor { .. });
        let foreign = |m: &ModulePath| {
            let n = self.env.lookup_public_kind(m, name, is_ctor)?;
            match n.kind {
                NameKind::Constructor { arity, .. } => Some((n.symbol.clone(), arity)),
                _ => None,
            }
        };
        let found = if qual.is_empty() {
            self.exception_in_expression(name, &foreign)
                .or_else(|| {
                    let mut frames = self.frames.iter().rev();
                    frames.find_map(|f| f.find_exception(name, foreign))
                })
                .or_else(|| self.opens.iter().rev().find_map(foreign))
        } else {
            match self.resolve_module_ref(qual)? {
                ModRef::Own => {
                    let mut own = self.exceptions.iter().rev();
                    own.find(|e| e.name == *name && e.home == self.module_path)
                        .map(of)
                        .or_else(|| foreign(&self.module_path))
                }
                ModRef::Input(m) => foreign(&m),
            }
        };
        let predefined = || externs::predef_exception(name).filter(|_| qual.is_empty());
        found
            .map(|(symbol, arity)| self.exception_ctor(&symbol, arity))
            .or_else(predefined)
    }

    /// The exception `name` of the `let exception`s and the `open`s around this expression.
    fn exception_in_expression(
        &self,
        name: &str,
        foreign: &dyn Fn(&ModulePath) -> Option<(String, usize)>,
    ) -> Option<(String, usize)> {
        let mut end = self.opens.len();
        let base = self.local_open_base.unwrap_or(end).min(end);
        for (depth, e) in self.local_exceptions.iter().rev() {
            let start = (*depth).clamp(base, end);
            let opened = self.opens[start..end].iter().rev().find_map(foreign);
            if opened.is_some() {
                return opened;
            }
            if e.name == name {
                return Some((e.symbol.clone(), e.arity));
            }
            end = start;
        }
        self.opens[base.min(end)..end]
            .iter()
            .rev()
            .find_map(foreign)
    }

    /// The type constructors `name` of `module`, or of the whole program, and of the type `ty` if it
    /// is given. The first of the lists that has a fitting one counts.
    fn constructors(
        &self,
        name: &str,
        module: Option<&ModulePath>,
        ty: Option<&str>,
    ) -> Vec<Vec<Variant>> {
        let table = self.labels.borrow();
        let tables = [
            &library().variants,
            &self.program().variants,
            &table.variants,
        ];
        let modules = module.map(|m| self.with_includes(m));
        let all: Vec<&Variant> = tables
            .iter()
            .filter_map(|t| t.get(name))
            .flatten()
            .filter(|v| ty.is_none_or(|t| t == v.of))
            .filter(|v| modules.as_ref().is_none_or(|ms| ms.contains(&v.module)))
            .collect();
        let only = |keep: &dyn Fn(&Variant) -> bool| -> Vec<Variant> {
            all.iter()
                .filter(|v| keep(v))
                .map(|v| (*v).clone())
                .collect()
        };
        let everything = |_: &Variant| true;
        if module.is_some() {
            return vec![only(&everything)];
        }
        if self.ignores_labels() {
            // The library does not use the constructors of the program.
            let top = self.module_path.0.first();
            return vec![
                only(&|v| v.seen != Seen::Input && v.module.0.first() == top),
                only(&|v| v.seen == Seen::Library),
                only(&|v| v.seen != Seen::Input),
            ];
        }
        vec![only(&|v| v.seen != Seen::Hidden), only(&everything)]
    }

    /// `module`, and the modules that it includes.
    fn with_includes(&self, module: &ModulePath) -> BTreeSet<ModulePath> {
        let mut out = BTreeSet::new();
        let mut left = vec![module.clone()];
        while let Some(m) = left.pop() {
            let m = self.env.unaliased(&m).unwrap_or(m);
            if let Some(entry) = self.env.modules.get(&m).filter(|_| !out.contains(&m)) {
                left.extend(entry.includes.iter().cloned());
            }
            out.insert(m);
        }
        out
    }

    /// Whether a value of the type `shape` may be a tuple of `n` parts.
    fn may_be_tuple(&self, shape: &LabelType, n: usize) -> bool {
        let mut shape = shape.clone();
        for _ in 0..HOPS_MAX {
            shape = match shape {
                LabelType::Tuple(parts) => return parts == n,
                LabelType::Data | LabelType::Fn(..) => return false,
                LabelType::Name {
                    space,
                    from,
                    name,
                    or,
                } => from
                    .iter()
                    .find_map(|m| {
                        let one = std::slice::from_ref(m);
                        self.named(Space::Shape, one, &name)
                            .or_else(|| self.named(space, one, &name))
                    })
                    .unwrap_or(*or),
                _ => return true,
            };
        }
        true
    }

    /// The numbers of arguments that the type constructor `name` may have here.
    fn variants(
        &self,
        name: &str,
        written: Written,
        module: Option<&ModulePath>,
        ty: Option<&str>,
    ) -> Vec<usize> {
        for all in self.constructors(name, module, ty) {
            let mut arities: BTreeSet<usize> = all.iter().map(|v| v.arity).collect();
            arities.retain(|n| written.fits(*n));
            if let Written::Tuple(n) = written
                && arities.contains(&n)
            {
                let mut ones = all.iter().filter(|v| v.arity == 1);
                if !ones.any(|v| self.may_be_tuple(&v.shape, n)) {
                    arities.remove(&1);
                }
            }
            if !arities.is_empty() {
                // The number that is written comes first.
                return arities.into_iter().rev().collect();
            }
        }
        Vec::new()
    }

    /// The constructors `name` of the type `path`, through its aliases.
    fn variants_of_type(&self, name: &str, written: Written, path: &[String]) -> Vec<usize> {
        let mut ty = self.type_named(path);
        for _ in 0..HOPS_MAX {
            let LabelType::Name {
                space,
                from,
                name: type_name,
                ..
            } = ty
            else {
                break;
            };
            for m in &from {
                let found = self.variants(name, written, Some(m), Some(&type_name));
                if !found.is_empty() {
                    return found;
                }
            }
            let Some(next) = self.named(space, &from, &type_name) else {
                break;
            };
            ty = next;
        }
        Vec::new()
    }

    /// Whether the declaration of the type `path` shows no constructors, as `type t = ..` does.
    fn is_open_type(&self, path: &[String]) -> bool {
        match self.type_named(path) {
            LabelType::Name { from, name, .. } => {
                let shape = self.named(Space::Shape, &from, &name);
                shape == Some(LabelType::Unknown)
            }
            _ => false,
        }
    }

    /// The exception and the type constructors that `path` may be.
    fn candidates(
        &self,
        path: &[String],
        written: Written,
        want: Option<Want>,
    ) -> (Option<Ctor>, Vec<usize>) {
        let Some((name, qual)) = path.split_last() else {
            return (None, Vec::new());
        };
        let exception = self.exception_named(path);
        let fitting = exception.clone().filter(|e| written.fits(e.2));
        let any = || {
            let module = if qual.is_empty() {
                None
            } else {
                Some(match self.resolve_module_ref(qual) {
                    Some(ModRef::Own) => self.module_path.clone(),
                    Some(ModRef::Input(m)) => m,
                    None => return Vec::new(),
                })
            };
            self.variants(name, written, module.as_ref(), None)
        };
        let (exception_found, types) = match want {
            Some(Want::Exception) => (exception.clone(), Vec::new()),
            Some(Want::Type(ty)) if ty.as_slice() == ["exn"] && exception.is_some() => {
                (exception.clone(), Vec::new())
            }
            Some(Want::Type(ty)) => match self.variants_of_type(name, written, &ty) {
                found if found.is_empty() && fitting.is_some() && self.is_open_type(&ty) => {
                    (fitting, found)
                }
                found if found.is_empty() => (fitting, any()),
                found => (None, found),
            },
            None => (fitting, any()),
        };
        if exception_found.is_none() && types.is_empty() {
            // The number of arguments of `exception X = M.Y` is not known.
            return (exception, types);
        }
        (exception_found, types)
    }

    fn both(cl: &CstNode, name: &str) -> String {
        let at = cl.span.start;
        format!(
            "{}:{}: `{name}` is both an exception and a constructor; write its type, as in \
             `({name} : exn)`",
            at.line, at.column
        )
    }

    /// The constructor that the expression `cl arg` makes.
    pub(super) fn ctor_to_make(
        &mut self,
        cl: &CstNode,
        arg: Option<&CstNode>,
    ) -> Result<Ctor, String> {
        let path = written_path(cl);
        let name = path.last().cloned().unwrap_or_default();
        let written = match Written::of(arg) {
            Written::Any => Written::One,
            written => written,
        };
        let want = self.wants.borrow_mut().remove(&cl.span.start.offset);
        let (exception, types) = self.candidates(&path, written, want);
        if let Some(e) = exception {
            if types.is_empty() || types.iter().any(|n| variant(&name, *n).1 == e.1) {
                self.ctors.register_fixed(e.0.clone(), e.1, e.2);
                return Ok(e);
            }
            return Err(Self::both(cl, &name));
        }
        match types.as_slice() {
            [] => Err(unresolved_name(cl)),
            [arity] => {
                let (symbol, tag) = self.register_variant(&name, *arity);
                Ok((symbol, tag, *arity))
            }
            [arity, ..] => {
                let at = cl.span.start;
                let names: Vec<String> = ('a'..='z').take(*arity).map(String::from).collect();
                Err(format!(
                    "{}:{}: constructor `{name}` may take {arity} arguments or one tuple; write \
                     its type, as in `({name} ({}) : t)`",
                    at.line,
                    at.column,
                    names.join(", ")
                ))
            }
        }
    }

    /// The exception that `cl` names without its arguments.
    pub(super) fn extension(&self, cl: &CstNode) -> Result<Ctor, String> {
        self.exception_named(&written_path(cl))
            .ok_or_else(|| unresolved_name(cl))
    }

    /// The constructors that the pattern `cl arg` matches.
    pub(super) fn ctors_to_match(
        &mut self,
        cl: &CstNode,
        arg: Option<&CstNode>,
    ) -> Result<Vec<Ctor>, String> {
        let path = written_path(cl);
        let name = path.last().cloned().unwrap_or_default();
        let want = self.wants.borrow_mut().remove(&cl.span.start.offset);
        let (exception, types) = self.candidates(&path, Written::of(arg), want);
        let mut out: Vec<Ctor> = types
            .iter()
            .map(|n| {
                let (symbol, tag) = self.register_variant(&name, *n);
                (symbol, tag, *n)
            })
            .collect();
        if let Some(e) = exception
            && out.iter().all(|c| c.1 != e.1)
        {
            // The tag of a type constructor may be that of another exception.
            let sharing = &self.program().sharing;
            if out.iter().any(|c| sharing.contains(&c.1)) {
                return Err(Self::both(cl, &name));
            }
            self.ctors.register_fixed(e.0.clone(), e.1, e.2);
            out.push(e);
        }
        if out.is_empty() {
            return Err(unresolved_name(cl));
        }
        Ok(out)
    }

    /// The expression `node` is an exception.
    pub(super) fn want_exception(&self, node: &CstNode) {
        if let Some(cl) = made_in(node) {
            let at = cl.span.start.offset;
            self.wants.borrow_mut().insert(at, Want::Exception);
        }
    }

    /// The pattern `node` is for exceptions.
    pub(super) fn want_exceptions(&self, node: &CstNode) {
        let mut found = Vec::new();
        matched_in(node, &mut found);
        let ats = found.into_iter().map(|cl| cl.span.start.offset);
        let mut wants = self.wants.borrow_mut();
        wants.extend(ats.map(|at| (at, Want::Exception)));
    }

    /// The expression or the pattern `node` has the type that `ty` writes.
    pub(super) fn want_type(&self, node: &CstNode, ty: &CstNode) {
        let Some(path) = named_type(ty) else {
            return;
        };
        let mut found: Vec<&CstNode> = made_in(node).into_iter().collect();
        if node.kind == "Pattern" {
            found.clear();
            matched_in(node, &mut found);
        }
        for cl in found {
            let want = Want::Type(path.clone());
            let mut wants = self.wants.borrow_mut();
            wants.insert(cl.span.start.offset, want);
        }
    }

    /// The type that a `let` writes for its name or its pattern holds for its value.
    pub(super) fn want_type_of_binding(&self, b: &CstNode) {
        let pattern = b.child_rule("Pattern").and_then(typed_pattern);
        let place = b.child_rule("TypeConstraint").or(pattern).unwrap_or(b);
        if let (Some(value), Some(ty)) = (b.child_rule("SeqExpr"), place.child_rule("CoreType")) {
            self.want_type(value, ty);
        }
    }
}

/// The name in the symbol of an exception whose name its module has already.
pub(crate) fn again(name: &str, at: usize) -> String {
    format!("{name}__at{at}")
}

fn written_path(cl: &CstNode) -> Vec<String> {
    let text = cl.collect_text();
    text.split('.').map(plain_name).collect()
}

/// `text` without the parentheses of `( :: )`.
fn plain_name(text: &str) -> String {
    let name = text.trim();
    let operator = name.strip_prefix('(').and_then(|n| n.strip_suffix(')'));
    match operator.map(str::trim) {
        Some("::") => "::".to_owned(),
        _ => name.to_owned(),
    }
}

/// The name that `decl` declares, unless it is a constant of the language.
pub(super) fn constructor_name(decl: &CstNode) -> Option<String> {
    let name = decl.child_rule("ConstrIdent")?.collect_text();
    let name: String = name.chars().filter(|c| !c.is_whitespace()).collect();
    match name.as_str() {
        "true" | "false" | "()" => None,
        "(::)" => Some("::".to_owned()),
        _ => Some(name),
    }
}

/// The key that says that `field` of the record `ctor` holds a cell.
pub(super) fn cell_key(ctor: &str, field: &str) -> String {
    Space::Cell.key(&format!("{ctor}.{field}"))
}
