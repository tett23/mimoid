//! Which declaration a name stands for (ADR 0325).
//!
//! A name is in scope after its declaration, and the last one before the place that uses it is
//! the one it stands for. An `open` declares the names of its module there. The names of the
//! enclosing modules come next, from the inside, and those of the library are the last.

use super::{
    ActiveCase, ActiveKind, CORE_CHUNKS, Case, FileScope, LowerCtx, Resolved, fsharp_core_chunk,
    is_rec_module, nested_module,
};
use mimoid_lang_common::names::{
    ExportedName, LiteralValue, ModulePath, NameKind, qualified_symbol,
};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// What a declaration of this file says about a name.
#[derive(Debug, Clone)]
pub(super) enum Meaning {
    /// A function or a value, with its constant when it has the attribute `Literal`.
    Value(Option<LiteralValue>),
    /// The case of an enumeration.
    Constant(LiteralValue),
    Case(Case),
    /// The case of an active pattern. Only the definition, which ends at `end`, makes its value.
    Active {
        case: ActiveCase,
        end: usize,
    },
}

/// A declaration of a name. `from` is the offset where its scope starts, and `start` that of the
/// declaration.
#[derive(Debug, Clone)]
struct Declared {
    from: usize,
    start: usize,
    meaning: Meaning,
}

/// The place where the names of a module come in scope.
#[derive(Debug, Clone)]
struct Opened {
    from: usize,
    module: ModulePath,
    /// The module has the attribute `AutoOpen`.
    is_auto: bool,
}

/// A module abbreviation `module M = A.B` in scope after `from`.
#[derive(Debug, Clone)]
struct ModuleAlias {
    from: usize,
    target: ModulePath,
}

#[derive(Debug, Clone, Default)]
struct Declarations {
    names: BTreeMap<String, Vec<Declared>>,
    opened: Vec<Opened>,
    aliases: BTreeMap<String, Vec<ModuleAlias>>,
}

/// The declarations of this file.
#[derive(Debug, Clone, Default)]
pub(crate) struct FileNames {
    modules: BTreeMap<ModulePath, Declarations>,
    /// The offset where the scope of each nested module starts.
    nested: BTreeMap<ModulePath, usize>,
    /// The declarations are those of a module or a namespace with `rec`, whose names are in
    /// scope from its start.
    is_rec: bool,
}

/// The two kinds of places that use a name. A value does not hide a case in a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Usage {
    Expression,
    Pattern,
}

impl Declared {
    fn is_in_scope(&self, usage: Usage, here: usize) -> bool {
        match (&self.meaning, usage) {
            (Meaning::Active { end, .. }, Usage::Expression) => self.start < here && here <= *end,
            (Meaning::Value(None), Usage::Pattern) => false,
            _ => self.from < here,
        }
    }
}

/// What a name stands for.
#[derive(Debug, Clone, Default)]
struct Found {
    module: ModulePath,
    resolved: Option<Resolved>,
    literal: Option<LiteralValue>,
    active: Option<ActiveCase>,
}

impl FileNames {
    fn from(&self, start: usize) -> usize {
        if self.is_rec { 0 } else { start }
    }

    fn declare(&mut self, module: &ModulePath, name: &str, declared: Declared) {
        let names = &mut self.modules.entry(module.clone()).or_default().names;
        let names = names.entry(name.to_owned()).or_default();
        if !names.iter().any(|d| d.start == declared.start) {
            names.push(declared);
            names.sort_by_key(|d| d.start);
        }
    }

    fn open(&mut self, module: &ModulePath, opened: Opened) {
        let module = self.modules.entry(module.clone()).or_default();
        module.opened.push(opened);
        module.opened.sort_by_key(|o| o.from);
    }

    fn declare_alias(&mut self, module: &ModulePath, name: &str, alias: ModuleAlias) {
        let aliases = &mut self.modules.entry(module.clone()).or_default().aliases;
        let entries = aliases.entry(name.to_owned()).or_default();
        entries.push(alias);
        entries.sort_by_key(|a| a.from);
    }

    fn last_alias(&self, module: &ModulePath, name: &str, here: usize) -> Option<&ModulePath> {
        self.modules
            .get(module)?
            .aliases
            .get(name)?
            .iter()
            .rev()
            .find(|a| a.from < here)
            .map(|a| &a.target)
    }

    fn names(&self, module: &ModulePath, name: &str) -> &[Declared] {
        self.modules
            .get(module)
            .and_then(|m| m.names.get(name))
            .map_or(&[], Vec::as_slice)
    }

    /// The last declaration of `name` in `module` before `here`.
    fn last(
        &self,
        module: &ModulePath,
        name: &str,
        usage: Usage,
        here: usize,
    ) -> Option<&Declared> {
        let mut names = self.names(module, name).iter().rev();
        names.find(|d| d.is_in_scope(usage, here))
    }

    /// The modules that `module` opens before `here`, the last one first.
    fn opened(&self, module: &ModulePath, here: usize) -> impl Iterator<Item = &Opened> {
        let opened = self.modules.get(module).map(|m| m.opened.as_slice());
        let opened = opened.unwrap_or_default().iter().rev();
        opened.filter(move |o| o.from < here)
    }

    /// The cases of the active pattern that the function `symbol` defines.
    pub(crate) fn cases_of(&self, symbol: &str) -> Vec<(&String, &ActiveCase)> {
        let names = self.modules.values().flat_map(|m| &m.names);
        names
            .flat_map(|(name, declared)| declared.iter().map(move |d| (name, d)))
            .filter_map(|(name, d)| match &d.meaning {
                Meaning::Active { case, .. } if case.fn_sym == symbol => Some((name, case)),
                _ => None,
            })
            .collect()
    }
}

/// The function of an active pattern in `names` that has the case `name`.
fn pattern_function<'a>(names: &'a [ExportedName], name: &str) -> Option<&'a ExportedName> {
    names.iter().find(|n| {
        n.name
            .strip_prefix("(|")
            .and_then(|cases| cases.strip_suffix("|)"))
            .is_some_and(|cases| name != "_" && cases.split('|').any(|case| case == name))
    })
}

impl LowerCtx {
    /// Read the declarations of all modules of the file, so that a name that comes later is not
    /// one that another file declares.
    pub(crate) fn declare_file(&mut self, scopes: &[FileScope]) {
        for scope in scopes {
            self.declare_module(scope.path.clone(), &scope.decls, scope.is_rec);
        }
    }

    pub(super) fn declare_module(&mut self, path: ModulePath, decls: &[&CstNode], is_rec: bool) {
        let saved = self.enter_module(path.clone(), decls, is_rec);
        for d in decls {
            let Some((name, inner, auto_open)) = nested_module(d) else {
                continue;
            };
            let nested = path.child(&name);
            let end = d.span.end.offset;
            let names = Rc::make_mut(&mut self.file_names);
            let from = names.from(end);
            names.nested.insert(nested.clone(), from);
            self.declare_module(nested.clone(), &inner, is_rec || is_rec_module(d));
            if auto_open {
                for module in self.with_auto_opened(nested) {
                    let is_auto = true;
                    Rc::make_mut(&mut self.file_names).open(
                        &path,
                        Opened {
                            from,
                            module,
                            is_auto,
                        },
                    );
                }
            }
        }
        self.leave_module(saved);
    }

    /// Set whether the names of the module are in scope from its start, and give what it was.
    pub(super) fn set_rec(&mut self, is_rec: bool) -> bool {
        std::mem::replace(&mut Rc::make_mut(&mut self.file_names).is_rec, is_rec)
    }

    pub(crate) fn is_rec(&self) -> bool {
        self.file_names.is_rec
    }

    /// Another part of the namespace `path` does not have the `open`s of the part before it.
    pub(super) fn close_modules(&mut self, path: &ModulePath) {
        if let Some(module) = Rc::make_mut(&mut self.file_names).modules.get_mut(path) {
            module.opened.retain(|o| o.is_auto);
        }
    }

    /// Declare `name` in this module, in scope after the offset `from`.
    pub(super) fn declare(&mut self, name: &str, from: usize, start: usize, meaning: Meaning) {
        let names = Rc::make_mut(&mut self.file_names);
        let from = names.from(from);
        let declared = Declared {
            from,
            start,
            meaning,
        };
        names.declare(&self.module_path, name, declared);
    }

    /// Bring the names of `module` in scope after this declaration.
    pub(super) fn declare_open(&mut self, module: ModulePath) {
        let opened = Opened {
            from: self.here,
            module,
            is_auto: false,
        };
        Rc::make_mut(&mut self.file_names).open(&self.module_path, opened);
    }

    /// Register a module abbreviation `module alias = target` in the current module.
    pub(crate) fn declare_module_abbrev(&mut self, alias: &str, from: usize, target: ModulePath) {
        let names = Rc::make_mut(&mut self.file_names);
        let from = names.from(from);
        names.declare_alias(&self.module_path, alias, ModuleAlias { from, target });
    }

    /// `module` and the `[<AutoOpen>]` modules in it, the last one first.
    pub(super) fn with_auto_opened(&self, module: ModulePath) -> Vec<ModulePath> {
        let auto = self.auto_opened(&module);
        std::iter::once(module).chain(auto).collect()
    }

    /// The modules around the place that is read, from the inside to the root.
    fn levels(&self) -> impl Iterator<Item = ModulePath> + '_ {
        self.module_path
            .ancestors()
            .chain(std::iter::once(ModulePath::default()))
    }

    fn is_inside(&self, module: &ModulePath) -> bool {
        self.module_path.0.starts_with(&module.0)
    }

    /// Whether the place that is read can name `module`: a nested module of this file is in
    /// scope after its end, and in itself.
    fn is_module_in_scope(&self, module: &ModulePath) -> bool {
        module.ancestors().all(|m| {
            let from = self.file_names.nested.get(&m);
            self.is_inside(&m) || from.is_none_or(|from| *from < self.here)
        })
    }

    /// What the unqualified `name` stands for.
    fn find_unqualified(&self, name: &str, usage: Usage) -> Option<Found> {
        self.levels().find_map(|level| {
            let names = &self.file_names;
            let declared = names.last(&level, name, usage, self.here).map(|d| d.from);
            let opened: Vec<&Opened> = names.opened(&level, self.here).collect();
            let is_after = |o: &&&Opened| declared.is_none_or(|from| o.from >= from);
            let (after, before) = opened.split_at(opened.iter().filter(is_after).count());
            let in_opened = |o: &&Opened| self.meaning(&o.module, name, false, usage);
            after
                .iter()
                .find_map(in_opened)
                .or_else(|| self.meaning(&level, name, true, usage))
                .or_else(|| before.iter().find_map(in_opened))
                .or_else(|| {
                    // The modules of other files.
                    let others = self.auto_opened(&level).into_iter();
                    others
                        .filter(|m| !names.nested.contains_key(m))
                        .find_map(|m| self.meaning(&m, name, false, usage))
                })
        })
    }

    /// What `x`, `M.x` or `M.Type.Case` stands for. The longest qualifier that is a module comes
    /// first.
    fn find(&self, path: &[String], usage: Usage) -> Option<Found> {
        (0..path.len()).rev().find_map(|k| {
            let (qualifier, rest) = path.split_at(k);
            let name = rest.join(".");
            if qualifier.is_empty() {
                return self.find_unqualified(&name, usage);
            }
            self.module_refs(qualifier, false)
                .iter()
                .find_map(|m| self.meaning(m, &name, self.is_inside(m), usage))
        })
    }

    /// The modules that the qualifier `M` (of `M.x`, or of `open M` when `namespaces` is set,
    /// which also accepts a namespace that holds modules among the inputs) can stand for, the
    /// nearest first: the nested modules and the parts of the opened modules from this module
    /// outward, the full path, and a path relative to the namespace of this module.
    fn module_refs(&self, qualifier: &[String], namespaces: bool) -> Vec<ModulePath> {
        let Some(first) = qualifier.first() else {
            return Vec::new();
        };
        let relative = |base: &ModulePath| {
            let mut p = base.clone();
            p.0.extend(qualifier.iter().cloned());
            p
        };
        let near = self.levels().flat_map(|level| {
            let alias = self
                .file_names
                .last_alias(&level, first, self.here)
                .map(|target| {
                    let mut p = target.clone();
                    p.0.extend(qualifier[1..].iter().cloned());
                    p
                });
            let nested = self.file_names.nested.get(&level.child(first));
            let from = nested.copied().unwrap_or(0);
            let own = relative(&level);
            let own = (!level.0.is_empty() && !self.is_inside(&own)).then_some((from, own));
            let opened = self.file_names.opened(&level, self.here);
            let mut found: Vec<(usize, ModulePath)> = opened
                .map(|o| (o.from, relative(&o.module)))
                .chain(own)
                .collect();
            found.sort_by_key(|(from, _)| std::cmp::Reverse(*from));
            let others = self.auto_opened(&level).into_iter();
            let others = others.map(|m| relative(&m)).collect::<Vec<_>>();
            alias
                .into_iter()
                .chain(found.into_iter().map(|(_, m)| m))
                .chain(others)
        });
        let stripped = match qualifier {
            [a, b, c, rest @ ..]
                if a == "Microsoft" && b == "FSharp" && (c == "Core" || c == "Collections") =>
            {
                Some(ModulePath(rest.to_vec()))
            }
            [a, b, rest @ ..] if a == "FSharp" && (b == "Core" || b == "Collections") => {
                Some(ModulePath(rest.to_vec()))
            }
            _ => None,
        };
        let is_known = |p: &ModulePath| {
            self.env.has_module(p)
                || *p == self.module_path
                || (namespaces
                    && self
                        .env
                        .modules
                        .keys()
                        .any(|k| k.0.len() > p.0.len() && k.0.starts_with(&p.0)))
        };
        let mut seen = BTreeSet::new();
        near.chain(std::iter::once(ModulePath(qualifier.to_vec())))
            .chain(stripped)
            .chain(std::iter::once(relative(&self.namespace())))
            .filter(|p| is_known(p) && self.is_module_in_scope(p))
            .filter(|p| seen.insert(p.clone()))
            .collect()
    }

    /// The nearest module that the qualifier `M` can stand for.
    pub(crate) fn resolve_module_ref(
        &self,
        qualifier: &[String],
        namespaces: bool,
    ) -> Option<ModulePath> {
        self.module_refs(qualifier, namespaces).into_iter().next()
    }

    /// What `name` is in `module`, where `private` tells whether its private names count.
    fn meaning(
        &self,
        module: &ModulePath,
        name: &str,
        private: bool,
        usage: Usage,
    ) -> Option<Found> {
        let found = Found {
            module: module.clone(),
            ..Found::default()
        };
        if self.file_names.names(module, name).is_empty() {
            return self.exported_meaning(name, private, usage, found);
        }
        let declared = self.file_names.last(module, name, usage, self.here)?;
        let is_public = |name: &str| private || self.env.lookup_public(module, name).is_some();
        let ctor = |(sym, tag, arity): Case| Resolved::Ctor { sym, tag, arity };
        match &declared.meaning {
            Meaning::Constant(value) => Some(Found {
                literal: Some(value.clone()),
                ..found
            }),
            Meaning::Value(literal) if is_public(name) => {
                let sym = qualified_symbol(module, name);
                let resolved = Resolved::Func {
                    arity: self.fn_arities.get(&sym).copied().unwrap_or(0),
                    ret_float: self.fn_ret_float.get(&sym).copied().unwrap_or(false),
                    sym,
                };
                Some(Found {
                    resolved: Some(resolved),
                    literal: literal.clone(),
                    ..found
                })
            }
            Meaning::Case(case) if is_public(name) => Some(Found {
                resolved: Some(ctor(case.clone())),
                ..found
            }),
            Meaning::Active { case, .. } => {
                let names = self.env.names(module).unwrap_or_default();
                let is_function = |n: &&ExportedName| n.symbol == case.fn_sym;
                let function = names.iter().find(is_function);
                (private || function.is_some_and(|f| f.public)).then(|| Found {
                    resolved: match &case.kind {
                        ActiveKind::Choice {
                            ctor: sym,
                            tag,
                            arity,
                        } => Some(ctor((sym.clone(), *tag, *arity))),
                        ActiveKind::Partial | ActiveKind::Single => None,
                    },
                    active: Some(case.clone()),
                    ..found
                })
            }
            Meaning::Value(_) | Meaning::Case(_) => None,
        }
    }

    /// What `name` is in the module of `found`, which another file declares.
    fn exported_meaning(
        &self,
        name: &str,
        private: bool,
        usage: Usage,
        found: Found,
    ) -> Option<Found> {
        let module = &found.module;
        let active = match self.env.names(module) {
            Some(names) if usage == Usage::Pattern => pattern_function(names, name)
                .filter(|f| private || f.public)
                .and_then(|f| {
                    let NameKind::Function { arity } = f.kind else {
                        return None;
                    };
                    let kind = match self.env.lookup(module, name) {
                        _ if f.name.ends_with("|_|)") => ActiveKind::Partial,
                        _ if f.name == format!("(|{name}|)") => ActiveKind::Single,
                        Some(case) => match case.kind {
                            NameKind::Constructor { tag, arity } => ActiveKind::Choice {
                                ctor: case.symbol.clone(),
                                tag,
                                arity,
                            },
                            _ => return None,
                        },
                        None => return None,
                    };
                    Some(ActiveCase {
                        fn_sym: f.symbol.clone(),
                        params: arity,
                        kind,
                    })
                }),
            _ => None,
        };
        let literal = self.env.lookup_literal(module, name).cloned();
        let resolved = self
            .exported(module, name, private)
            .filter(|r| usage == Usage::Expression || matches!(r, Resolved::Ctor { .. }));
        (active.is_some() || literal.is_some() || resolved.is_some()).then_some(Found {
            resolved,
            literal,
            active,
            ..found
        })
    }

    /// Resolve a reference that is not a local variable (ADR 0052, ADR 0325), where the types of
    /// `path` have their keys. Builtins are not resolved here. Foreign constructors are registered
    /// in this module.
    pub(super) fn find_name(&self, path: &[String], usage: Usage) -> Option<Resolved> {
        let resolved = self.find(path, usage)?.resolved?;
        if let Resolved::Ctor { sym, tag, arity } = &resolved {
            self.ctors
                .borrow_mut()
                .register_fixed(sym.clone(), *tag, *arity);
        }
        Some(resolved)
    }

    /// Whether the inputs define the unqualified `name`, which then hides that of the library.
    pub(crate) fn is_defined(&self, name: &str) -> bool {
        self.find_unqualified(name, Usage::Expression)
            .is_some_and(|f| f.resolved.is_some() && !self.is_embedded(&f.module))
    }

    /// Whether `module` is one of the embedded library.
    pub(super) fn is_embedded(&self, module: &ModulePath) -> bool {
        let [name] = module.0.as_slice() else {
            return false;
        };
        if self.is_stdlib_unit || !CORE_CHUNKS.contains(&name.as_str()) {
            return false;
        }
        let Ok(Some((_, library))) = fsharp_core_chunk(name) else {
            return false;
        };
        let names = self.env.names(module).unwrap_or_default();
        let symbols = || names.iter().map(|n| &n.symbol);
        let mut modules = library.modules.iter();
        modules.any(|m| m.path == *module && symbols().eq(m.names.iter().map(|n| &n.symbol)))
    }

    /// The constant that `path` names in an expression, or in a pattern when `in_pattern` is set.
    pub(crate) fn lookup_literal(&self, path: &[String], in_pattern: bool) -> Option<LiteralValue> {
        let usage = if in_pattern {
            Usage::Pattern
        } else {
            Usage::Expression
        };
        if let Some(found) = self.find(path, usage) {
            return found.literal;
        }
        let [alias, rest @ ..] = path else {
            return None;
        };
        if rest.is_empty() {
            return None;
        }
        let mut expanded = self.type_abbrevs.get(alias)?.clone();
        expanded.extend(rest.iter().cloned());
        self.find(&expanded, usage)?.literal
    }

    /// The case `name` of an active pattern (ADR 0063).
    pub(crate) fn active_case(&self, name: &str) -> Option<ActiveCase> {
        let path: Vec<String> = name.split('.').map(|p| p.trim().to_owned()).collect();
        self.find(&path, Usage::Pattern)?.active
    }

    /// The function `name` of the module `module` of the embedded library.
    pub(super) fn library_item(&self, module: &str, name: &str) -> Option<Resolved> {
        self.exported(&ModulePath::from_dotted(module), name, false)
    }
}
