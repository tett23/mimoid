//! Module-qualified names and the name environment shared by all inputs (ADR 0052).
//!
//! Each frontend collects a [`ModuleInterface`] from every input file before lowering any of
//! them; the CLI merges the interfaces into one [`NameEnv`] and passes it to every
//! `compile_source` call, so that a reference resolves against the definitions of all inputs.

use crate::ir::clean_sym;
use std::collections::BTreeMap;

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
    Function { arity: usize },
    Value,
    Constructor { tag: u32, arity: usize },
    Module,
}

/// One name a module defines: the source name, its symbol, its kind and its visibility.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedName {
    pub name: String,
    pub symbol: String,
    pub kind: NameKind,
    pub public: bool,
}

/// The modules and names that one input file defines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleInterface {
    pub input_index: usize,
    pub modules: Vec<(ModulePath, Vec<ExportedName>)>,
}

/// The interfaces of all inputs, merged by module path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameEnv {
    pub modules: BTreeMap<ModulePath, Vec<ExportedName>>,
}

impl NameEnv {
    /// Merge interfaces. The result does not depend on the order of `interfaces` (ADR 0052
    /// `I4`): within one interface the last definition of a name wins, and the names of a
    /// module that several inputs share are sorted by name and symbol.
    #[must_use]
    pub fn from_interfaces(interfaces: &[ModuleInterface]) -> Self {
        let mut modules: BTreeMap<ModulePath, Vec<ExportedName>> = BTreeMap::new();
        for iface in interfaces {
            for (path, names) in &iface.modules {
                let entry = modules.entry(path.clone()).or_default();
                let mut last: BTreeMap<(&str, bool), &ExportedName> = BTreeMap::new();
                for n in names {
                    last.insert((n.name.as_str(), is_constructor(n)), n);
                }
                entry.extend(last.into_values().cloned());
            }
        }
        for names in modules.values_mut() {
            names.sort_by(|a, b| (&a.name, &a.symbol).cmp(&(&b.name, &b.symbol)));
            names.dedup();
        }
        Self { modules }
    }

    #[must_use]
    pub fn has_module(&self, path: &ModulePath) -> bool {
        self.modules.contains_key(path)
    }

    /// Every name of `path`, public or not (for references from the same module).
    #[must_use]
    pub fn lookup(&self, path: &ModulePath, name: &str) -> Option<&ExportedName> {
        self.find(path, name, |_| true)
    }

    /// A public name of `path` (for references from other modules, ADR 0052 `I7`).
    #[must_use]
    pub fn lookup_public(&self, path: &ModulePath, name: &str) -> Option<&ExportedName> {
        self.find(path, name, |n| n.public)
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

    /// Every constructor named `name`, from all modules, in module-name order (ADR 0054).
    #[must_use]
    pub fn constructors_named(&self, name: &str) -> Vec<(&ModulePath, &ExportedName)> {
        self.modules
            .iter()
            .flat_map(|(path, names)| {
                names
                    .iter()
                    .filter(move |n| n.name == name && is_constructor(n))
                    .map(move |n| (path, n))
            })
            .collect()
    }

    fn find(
        &self,
        path: &ModulePath,
        name: &str,
        pred: impl Fn(&ExportedName) -> bool,
    ) -> Option<&ExportedName> {
        self.modules
            .get(path)?
            .iter()
            .find(|n| n.name == name && pred(n))
    }
}

fn is_constructor(n: &ExportedName) -> bool {
    matches!(n.kind, NameKind::Constructor { .. })
}

/// The symbol of a top-level function or constructor: the module path and the name joined
/// with dots and passed through `clean_sym` (`a.b.C` + `f` -> `a__b__C__f`).
#[must_use]
pub fn qualified_symbol(module: &ModulePath, name: &str) -> String {
    if module.0.is_empty() {
        clean_sym(name)
    } else {
        clean_sym(&format!("{}.{name}", module.dotted()))
    }
}

/// The symbol of a name the lowering generates (lambdas, lifted local functions, entry
/// wrappers): `<module path>__f<input index>__<name>`. With an empty `name` this is the
/// prefix to give [`crate::ir::Fresh::with_prefix`].
#[must_use]
pub fn generated_symbol(module: &ModulePath, input_index: usize, name: &str) -> String {
    let base = if module.0.is_empty() {
        String::new()
    } else {
        format!("{}__", clean_sym(&module.dotted()))
    };
    format!("{base}f{input_index}__{name}")
}
