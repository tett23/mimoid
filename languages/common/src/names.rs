//! Module-qualified names and the name environment shared by all inputs (ADR 0052).
//!
//! Each frontend collects a [`ModuleInterface`] from every input file before lowering any of
//! them; the CLI merges the interfaces into one [`NameEnv`] and passes it to every
//! `compile_source` call, so that a reference resolves against the definitions of all inputs.

use crate::infer::Inference;
use crate::labels::LabelType;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The full name of a module: dot-separated components. Empty is the root.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModulePath(pub Vec<String>);

impl ModulePath {
    /// Split `a.b.C` (or `a/b/c`) into components. The empty string is the root.
    #[must_use]
    pub fn from_dotted(s: &str) -> Self {
        Self(
            s.split(['.', '/'])
                .filter(|c| !c.is_empty())
                .map(ToOwned::to_owned)
                .collect(),
        )
    }

    /// The dot-separated form, `a.b.C`.
    #[must_use]
    pub fn dotted(&self) -> String {
        self.0.join(".")
    }

    /// This path, then each enclosing path outward, down to the first component; the root
    /// (empty) path is not included (ADR 0056).
    pub fn ancestors(&self) -> impl Iterator<Item = ModulePath> + '_ {
        (1..=self.0.len()).rev().map(|k| Self(self.0[..k].to_vec()))
    }

    /// A new path with `name` appended.
    #[must_use]
    pub fn child(&self, name: &str) -> Self {
        let mut out = self.0.clone();
        out.push(name.to_owned());
        Self(out)
    }
}

/// What a name in a module stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    Function {
        arity: usize,
    },
    Value,
    Constructor {
        tag: u32,
        arity: usize,
    },
    Module,
    /// The field `index` of the record type whose constructor is the symbol of the name
    /// (ADR 0287). `decl` counts the record types of the module in the order written.
    Field {
        tag: u32,
        arity: usize,
        index: usize,
        mutable: bool,
        decl: usize,
    },
}

/// One name a module defines: the source name, its symbol, its kind and its visibility.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedName {
    pub name: String,
    pub symbol: String,
    pub kind: NameKind,
    pub public: bool,
}

/// Literal scalar values (`enum` cases and `[<Literal>]` constants) exported by a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiteralValue {
    Int(i64),
    Bool(bool),
    Str(String),
    /// The bits of a floating-point number.
    Real(u64),
    /// A literal whose value the front end does not compute.
    Unknown,
}

/// Type constructor, members, and interface vtable layout exported by a module (ADR 0080).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeMemberExport {
    pub type_name: String,
    pub ctor_sym: Option<String>,
    pub ctor_tag: Option<u32>,
    pub ctor_arity: usize,
    /// `member_name -> (fn_sym, extra_arity, is_prop, is_static)`
    pub methods: BTreeMap<String, (String, usize, bool, bool)>,
    pub vtable_sym: Option<String>,
    pub vtable_tag: Option<u32>,
    pub vtable_slots: Vec<String>,
    /// The number of fields that a value of the type holds.
    pub field_count: usize,
    /// An assignment to a value of the type changes one place, and not the other copies.
    pub is_struct: bool,
    /// The base class, as the declaration names it.
    pub base: Option<String>,
    /// The name that the runtime of the language gives the type.
    pub runtime_name: String,
}

/// One module of an input file: its full path, the names it defines, the modules whose
/// public names it re-exports (OCaml `include`) and whether it is opened together with its
/// enclosing module (F# `[<AutoOpen>]`) (ADR 0056).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleEntry {
    pub path: ModulePath,
    pub names: Vec<ExportedName>,
    /// OCaml `include`: modules whose public names this module re-exports with their symbols.
    pub includes: Vec<ModulePath>,
    /// F# `[<AutoOpen>]`: opened together with the enclosing module.
    pub auto_open: bool,
    /// F# `.fsi` signature visibility filter (ADR 0080): when `Some`, only listed names stay
    /// public outside the implementation module.
    pub signature_public: Option<BTreeSet<String>>,
    /// Value names of a complete explicit OCaml interface. This records which functions
    /// can be specialized inside the implementation without changing cross-module lookup.
    pub interface_values: Option<BTreeSet<String>>,
    /// Literal constant values (`enum` cases and `[<Literal>]`) for expressions and patterns.
    pub literals: BTreeMap<String, LiteralValue>,
    /// Type member and interface metadata exported by this module.
    pub type_infos: BTreeMap<String, TypeMemberExport>,
    /// Return type names of exported functions/values (`fn_sym -> type_name`) (ADR 0080).
    pub ret_types: BTreeMap<String, String>,
    /// Koka `pub import`: unresolved `includes` resolve by unique path-suffix match (ADR 0075).
    pub suffix_includes: bool,
    /// OCaml: the labels of functions, by the keys of [`Space`](crate::labels::Space) (ADR 0314).
    pub labels: BTreeMap<String, LabelType>,
}

impl ModuleEntry {
    /// A module with `names`, no includes, not auto-opened.
    #[must_use]
    pub fn new(path: ModulePath, names: Vec<ExportedName>) -> Self {
        Self {
            path,
            names,
            includes: Vec::new(),
            auto_open: false,
            signature_public: None,
            interface_values: None,
            literals: BTreeMap::new(),
            type_infos: BTreeMap::new(),
            ret_types: BTreeMap::new(),
            suffix_includes: false,
            labels: BTreeMap::new(),
        }
    }
}

/// The modules and names that one input file defines. Nested modules are separate entries
/// with their full paths (ADR 0056).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleInterface {
    pub input_index: usize,
    pub modules: Vec<ModuleEntry>,
}

/// The interfaces of all inputs, merged by module path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameEnv {
    pub modules: BTreeMap<ModulePath, ModuleEntry>,
    /// The types that the inference of the frontend found (ADR 0303).
    pub inference: Arc<Inference>,
}

impl NameEnv {
    /// Merge interfaces. The result does not depend on the order of `interfaces` (ADR 0052
    /// `I4`, ADR 0056 `I7`): within one interface the last definition of a name wins, the
    /// names of a module that several inputs share are sorted by name and symbol, and the
    /// includes of such a module are sorted. Then each module gets the public names of the
    /// modules it includes, transitively and with their own symbols; a name the module
    /// defines itself, or one from a later include, wins. Include cycles stop at the module
    /// already being expanded.
    #[must_use]
    pub fn from_interfaces(interfaces: &[ModuleInterface]) -> Self {
        let mut raw: BTreeMap<ModulePath, (ModuleEntry, usize)> = BTreeMap::new();
        for iface in interfaces {
            for m in &iface.modules {
                let (entry, sources) = raw
                    .entry(m.path.clone())
                    .or_insert_with(|| (ModuleEntry::new(m.path.clone(), Vec::new()), 0));
                let mut last: BTreeMap<NameKey<'_>, &ExportedName> = BTreeMap::new();
                for n in &m.names {
                    last.insert(name_key(n), n);
                }
                entry.names.extend(last.into_values().cloned());
                entry.includes.extend(m.includes.iter().cloned());
                entry.auto_open |= m.auto_open;
                if let Some(ref sig) = m.signature_public {
                    match entry.signature_public {
                        Some(ref mut cur) => cur.extend(sig.iter().cloned()),
                        None => entry.signature_public = Some(sig.clone()),
                    }
                }
                if let Some(values) = &m.interface_values {
                    entry
                        .interface_values
                        .get_or_insert_with(BTreeSet::new)
                        .extend(values.iter().cloned());
                }
                for (k, v) in &m.literals {
                    entry.literals.insert(k.clone(), v.clone());
                }
                for (k, v) in &m.ret_types {
                    entry.ret_types.insert(k.clone(), v.clone());
                }
                for (k, ti) in &m.type_infos {
                    match entry.type_infos.get_mut(k) {
                        Some(cur) => {
                            if cur.ctor_sym.is_none() {
                                cur.ctor_sym.clone_from(&ti.ctor_sym);
                                cur.ctor_tag = ti.ctor_tag;
                                cur.ctor_arity = ti.ctor_arity;
                                cur.field_count = ti.field_count;
                                cur.is_struct = ti.is_struct;
                            }
                            cur.methods
                                .extend(ti.methods.iter().map(|(mk, mv)| (mk.clone(), mv.clone())));
                            if cur.base.is_none() {
                                cur.base.clone_from(&ti.base);
                            }
                            if cur.runtime_name.is_empty() {
                                cur.runtime_name.clone_from(&ti.runtime_name);
                            }
                            if cur.vtable_sym.is_none() {
                                cur.vtable_sym.clone_from(&ti.vtable_sym);
                                cur.vtable_tag = ti.vtable_tag;
                            }
                            for s in &ti.vtable_slots {
                                if !cur.vtable_slots.contains(s) {
                                    cur.vtable_slots.push(s.clone());
                                }
                            }
                        }
                        None => {
                            entry.type_infos.insert(k.clone(), ti.clone());
                        }
                    }
                }
                entry.suffix_includes |= m.suffix_includes;
                for (k, ty) in &m.labels {
                    let known = entry.labels.entry(k.clone()).or_insert(LabelType::Unknown);
                    if *known == LabelType::Unknown {
                        known.clone_from(ty);
                    }
                }
                *sources += 1;
            }
        }
        let mut raw: BTreeMap<ModulePath, ModuleEntry> = raw
            .into_iter()
            .map(|(path, (mut entry, sources))| {
                entry
                    .names
                    .sort_by(|a, b| (&a.name, &a.symbol).cmp(&(&b.name, &b.symbol)));
                entry.names.dedup();
                if let Some(ref sig_set) = entry.signature_public {
                    for n in &mut entry.names {
                        n.public = n.public && sig_set.contains(&n.name);
                    }
                }
                if sources > 1 {
                    entry.includes.sort();
                    entry.includes.dedup();
                }
                (path, entry)
            })
            .collect();
        let keys: Vec<ModulePath> = raw.keys().cloned().collect();
        for (path, entry) in &mut raw {
            if !entry.suffix_includes {
                continue;
            }
            for inc in &mut entry.includes {
                if !keys.contains(inc)
                    && let Some(resolved) = resolve_in_keys(&keys, path, inc)
                {
                    *inc = resolved;
                }
            }
        }
        let modules = raw
            .keys()
            .map(|path| {
                let mut entry = raw[path].clone();
                entry.names = expand_includes(&raw, path, &mut BTreeSet::new());
                entry
                    .names
                    .sort_by(|a, b| (&a.name, &a.symbol).cmp(&(&b.name, &b.symbol)));
                (path.clone(), entry)
            })
            .collect();
        Self {
            modules,
            inference: Arc::default(),
        }
    }

    #[must_use]
    pub fn has_module(&self, path: &ModulePath) -> bool {
        self.modules.contains_key(path)
    }

    /// The names of `path`, with the names its includes bring in (ADR 0056).
    #[must_use]
    pub fn names(&self, path: &ModulePath) -> Option<&[ExportedName]> {
        self.modules.get(path).map(|e| e.names.as_slice())
    }

    /// Resolve `target` from inside `from`: exact match first, otherwise the unique candidate
    /// whose trailing components match `target` with the longest common directory prefix and
    /// shortest total path (ADR 0075).
    #[must_use]
    pub fn resolve_suffix(&self, from: &ModulePath, target: &ModulePath) -> Option<ModulePath> {
        if self.has_module(target) {
            return Some(target.clone());
        }
        let keys: Vec<ModulePath> = self.modules.keys().cloned().collect();
        resolve_in_keys(&keys, from, target)
    }

    /// Every name of `path`, public or not (for references from the same module).
    #[must_use]
    pub fn lookup(&self, path: &ModulePath, name: &str) -> Option<&ExportedName> {
        self.find(path, name, |n| !is_field(n))
    }

    /// A public name of `path` (for references from other modules, ADR 0052 `I7`).
    #[must_use]
    pub fn lookup_public(&self, path: &ModulePath, name: &str) -> Option<&ExportedName> {
        self.find(path, name, |n| n.public && !is_field(n))
    }

    /// Like [`NameEnv::lookup_public`], restricted to names whose kind satisfies `pred`.
    #[must_use]
    pub fn lookup_public_kind(
        &self,
        path: &ModulePath,
        name: &str,
        pred: impl Fn(&NameKind) -> bool,
    ) -> Option<&ExportedName> {
        self.find(path, name, |n| n.public && pred(&n.kind))
    }

    /// An unqualified name seen from inside `from`: every name (public or not) of `from`,
    /// then of each enclosing module outward, the first whose kind satisfies `pred` (ADR
    /// 0056 `I2`). The root path is not searched. Returns the module it was found in.
    #[must_use]
    pub fn lookup_in_chain(
        &self,
        from: &ModulePath,
        name: &str,
        pred: impl Fn(&NameKind) -> bool,
    ) -> Option<(ModulePath, &ExportedName)> {
        from.ancestors()
            .find_map(|m| self.find(&m, name, |n| pred(&n.kind)).map(|n| (m, n)))
    }

    /// The nested module that the qualifier `qual` names from inside `from`: `qual` appended
    /// to `from`, then to each enclosing module outward (ADR 0056 `I3`). An enclosing module
    /// currently being defined (a prefix of `from`, including `from` itself) is excluded so
    /// `module M = struct ... M.x ... end` resolves `M` outward. The root path is not tried,
    /// so a qualifier that names no nested module falls back to the ADR 0052 order.
    #[must_use]
    pub fn find_nested_module(&self, from: &ModulePath, qual: &[String]) -> Option<ModulePath> {
        if qual.is_empty() {
            return None;
        }
        from.ancestors()
            .map(|m| ModulePath(m.0.iter().chain(qual).cloned().collect()))
            .find(|p| !from.0.starts_with(&p.0) && self.has_module(p))
    }

    /// The `[<AutoOpen>]` modules directly inside `path`, in path order (ADR 0056 `I6`).
    #[must_use]
    pub fn auto_open_children(&self, path: &ModulePath) -> Vec<&ModulePath> {
        self.modules
            .iter()
            .filter(|(p, e)| {
                e.auto_open && p.0.len() == path.0.len() + 1 && p.0.starts_with(&path.0)
            })
            .map(|(p, _)| p)
            .collect()
    }

    /// Every constructor named `name`, from all modules, in module-name order (ADR 0054).
    #[must_use]
    pub fn constructors_named(&self, name: &str) -> Vec<(&ModulePath, &ExportedName)> {
        self.modules
            .iter()
            .flat_map(|(path, entry)| {
                entry
                    .names
                    .iter()
                    .filter(move |n| n.name == name && is_constructor(n))
                    .map(move |n| (path, n))
            })
            .collect()
    }

    /// The public record fields named `name` of all modules, in module-name order (ADR 0287).
    #[must_use]
    pub fn fields_named(&self, name: &str) -> Vec<(&ModulePath, &ExportedName)> {
        self.modules
            .iter()
            .flat_map(|(path, entry)| {
                // `names` is sorted by name.
                let first = entry.names.partition_point(|n| n.name.as_str() < name);
                entry.names[first..]
                    .iter()
                    .take_while(move |n| n.name == name)
                    .filter(|n| n.public && is_field(n))
                    .map(move |n| (path, n))
            })
            .collect()
    }

    #[must_use]
    pub fn lookup_type_info(
        &self,
        path: &ModulePath,
        type_name: &str,
    ) -> Option<&TypeMemberExport> {
        self.modules.get(path)?.type_infos.get(type_name)
    }

    #[must_use]
    pub fn lookup_literal(&self, path: &ModulePath, name: &str) -> Option<&LiteralValue> {
        self.modules.get(path)?.literals.get(name)
    }

    #[must_use]
    pub fn lookup_ret_type(&self, fn_sym: &str) -> Option<&str> {
        self.modules
            .values()
            .find_map(|e| e.ret_types.get(fn_sym).map(String::as_str))
    }

    fn find(
        &self,
        path: &ModulePath,
        name: &str,
        pred: impl Fn(&ExportedName) -> bool,
    ) -> Option<&ExportedName> {
        self.modules
            .get(path)?
            .names
            .iter()
            .find(|n| n.name == name && pred(n))
    }
}

/// The names of `path` with the public names of its includes added (ADR 0056 `I5`). A name
/// already present (by name and constructor-ness) is not added again, so the module's own
/// names win, and later includes win over earlier ones. `visiting` breaks include cycles.
fn expand_includes(
    raw: &BTreeMap<ModulePath, ModuleEntry>,
    path: &ModulePath,
    visiting: &mut BTreeSet<ModulePath>,
) -> Vec<ExportedName> {
    let Some(entry) = raw.get(path) else {
        return Vec::new();
    };
    if !visiting.insert(path.clone()) {
        return entry.names.clone();
    }
    let mut names = entry.names.clone();
    for inc in entry.includes.iter().rev() {
        for n in expand_includes(raw, inc, visiting) {
            if n.public && !names.iter().any(|m| name_key(m) == name_key(&n)) {
                names.push(n);
            }
        }
    }
    visiting.remove(path);
    names
}

/// What makes two names of one module the same name: a value and a constructor may share a
/// name, and so may the fields of several record types.
type NameKey<'a> = (&'a str, bool, Option<&'a str>);

fn name_key(n: &ExportedName) -> NameKey<'_> {
    let record = is_field(n).then_some(n.symbol.as_str());
    (n.name.as_str(), is_constructor(n), record)
}

fn is_field(n: &ExportedName) -> bool {
    matches!(n.kind, NameKind::Field { .. })
}

fn is_constructor(n: &ExportedName) -> bool {
    matches!(n.kind, NameKind::Constructor { .. })
}

fn dir_components(p: &ModulePath) -> &[String] {
    if p.0.len() > 1 {
        &p.0[..p.0.len() - 1]
    } else {
        &[]
    }
}

fn common_prefix_len(a: &[String], b: &[String]) -> usize {
    a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count()
}

fn resolve_in_keys(
    keys: &[ModulePath],
    from: &ModulePath,
    target: &ModulePath,
) -> Option<ModulePath> {
    if target.0.is_empty() {
        return None;
    }
    if keys.contains(target) {
        return Some(target.clone());
    }
    let from_dir = dir_components(from);
    let mut best_score: Option<(usize, Reverse<usize>)> = None;
    let mut best_key: Option<&ModulePath> = None;
    let mut tied = false;
    for k in keys {
        if k.0.len() < target.0.len() || !k.0.ends_with(&target.0) {
            continue;
        }
        let score = (
            common_prefix_len(from_dir, dir_components(k)),
            Reverse(k.0.len()),
        );
        match best_score {
            None => {
                best_score = Some(score);
                best_key = Some(k);
                tied = false;
            }
            Some(s) if score > s => {
                best_score = Some(score);
                best_key = Some(k);
                tied = false;
            }
            Some(s) if score == s => {
                tied = true;
            }
            _ => {}
        }
    }
    if tied { None } else { best_key.cloned() }
}

/// One part of a symbol: a component of a module path or the name of a definition (ADR 0281).
/// Different names have different parts. A plain name, which has only letters, digits and
/// underscores, starts with a letter after at most one underscore, has no `__` and does not end
/// in `_`, is its own part. The part of any other name starts with `0`.
#[must_use]
pub fn symbol_part(name: &str) -> String {
    if name.is_empty() || is_plain(name) {
        return name.to_owned();
    }
    let mut out = "0".to_owned();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if let Some((_, spelled)) = SPELLED.iter().find(|(c, _)| *c == ch) {
            out.push_str(spelled);
        } else {
            out.push_str(&format!("_x{:x}z", u32::from(ch)));
        }
    }
    out
}

/// The characters that [`symbol_part`] spells with a name. No spelling starts another one, and
/// none starts with `_x`, which is for the other characters.
const SPELLED: [(char, &str); 22] = [
    ('_', "_u"),
    ('\'', "_q"),
    ('<', "_lt"),
    ('>', "_gt"),
    ('=', "_eq"),
    ('*', "_st"),
    ('+', "_pl"),
    ('-', "_mn"),
    ('/', "_dv"),
    ('$', "_dl"),
    (':', "_cl"),
    ('|', "_br"),
    ('!', "_ex"),
    ('&', "_am"),
    ('^', "_ct"),
    ('%', "_pc"),
    ('?', "_hk"),
    ('#', "_ha"),
    ('@', "_at"),
    ('\\', "_bs"),
    ('~', "_tl"),
    ('.', "_dt"),
];

/// The name of the definition with the symbol `symbol`: what [`symbol_part`] spelled.
#[must_use]
pub fn symbol_name(symbol: &str) -> String {
    // A part may start with `_`, and none ends with it, so of `___` the last `_` is the name's.
    let part = symbol.rfind("__").map_or(symbol, |i| {
        &symbol[if symbol[..i].ends_with('_') {
            i + 1
        } else {
            i + 2
        }..]
    });
    let Some(mut rest) = part.strip_prefix("_0").or_else(|| part.strip_prefix('0')) else {
        return part.to_owned();
    };
    let mut out = String::new();
    while let Some(ch) = rest.chars().next() {
        if let Some((c, spelled)) = SPELLED.iter().find(|(_, s)| rest.starts_with(s)) {
            out.push(*c);
            rest = &rest[spelled.len()..];
        } else if let Some((code, after)) = rest.strip_prefix("_x").and_then(|r| r.split_once('z'))
            && let Some(c) = u32::from_str_radix(code, 16).ok().and_then(char::from_u32)
        {
            out.push(c);
            rest = after;
        } else {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

fn is_plain(name: &str) -> bool {
    let first = name.strip_prefix('_').unwrap_or(name);
    first.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !name.contains("__")
        && !name.ends_with('_')
}

/// The symbol made of `parts`: the components of a module path and then the name (ADR 0281).
#[must_use]
pub fn symbol<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let parts: Vec<String> = parts.into_iter().map(symbol_part).collect();
    as_identifier(parts.join("__"))
}

/// The symbol of a function that the lowering makes from the module or the function `base`.
/// `kind` says what it is. No part of the name of a definition starts with `1` (ADR 0281).
#[must_use]
pub fn derived_symbol(base: &str, kind: &str) -> String {
    let separator = if base.is_empty() { "" } else { "__" };
    as_identifier(format!("{base}{separator}1{kind}"))
}

/// A symbol cannot start with a digit. No plain part starts with `_` and a digit.
fn as_identifier(symbol: String) -> String {
    if symbol.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{symbol}")
    } else {
        symbol
    }
}

/// The symbol of a top-level function or constructor: `a.b.C` + `f` -> `a__b__C__f`. A `main`
/// outside a module is `_0main`, because the native code generators show the symbol `main` to C
/// (ADR 0284). No other name is spelled so.
#[must_use]
pub fn qualified_symbol(module: &ModulePath, name: &str) -> String {
    if module.0.is_empty() && name == "main" {
        return "_0main".to_owned();
    }
    symbol(module.0.iter().map(String::as_str).chain([name]))
}

/// The symbol of a name the lowering generates (lambdas, lifted local functions, entry
/// wrappers): `<module path>__1f<input index>_<name>`. With an empty `name` this is the
/// prefix to give [`crate::ir::Fresh::with_prefix`].
#[must_use]
pub fn generated_symbol(module: &ModulePath, input_index: usize, name: &str) -> String {
    let base = symbol(module.0.iter().map(String::as_str));
    derived_symbol(&base, &format!("f{input_index}_{}", symbol_part(name)))
}
