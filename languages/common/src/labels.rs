//! The labels of the parameters of a function. Only OCaml has them (ADR 0314).

use crate::names::{ExportedName, ModulePath, NameEnv, NameKind};

/// The label of a parameter or of an argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamLabel {
    Plain,
    Labelled(String),
    Optional(String),
}

impl ParamLabel {
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Plain => None,
            Self::Labelled(name) | Self::Optional(name) => Some(name),
        }
    }
}

/// As much of a type as the labels need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelType {
    /// Nothing is known.
    Unknown,
    /// A type variable, which may be a function.
    Var,
    /// Not a function.
    Data,
    /// A tuple of this many parts, where only that matters: the types of values have `Data`.
    Tuple(usize),
    /// A function: its parameters, and the type of its result, which may be a function too. The
    /// type of an optional parameter is that of the value inside the `option`.
    Fn(Vec<(ParamLabel, LabelType)>, Box<LabelType>),
    /// The value or the type `name` of the first of the modules `from` that has it, else `or`.
    Name {
        space: Space,
        from: Vec<ModulePath>,
        name: String,
        or: Box<LabelType>,
    },
    /// The result of a function whose type is not known yet, for arguments with these labels.
    Applied(Box<LabelType>, Vec<ParamLabel>),
}

/// What a key of [`ModuleEntry::labels`](crate::names::ModuleEntry::labels) names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    /// A value that the signature of the module declares.
    Value,
    /// The symbol of a value.
    Symbol,
    Type,
    /// The symbol of a record type, a `.`, and a field.
    Field,
    /// A constructor, its type and the number of its arguments, apart by spaces. The value is the
    /// type of the only argument.
    Constructor,
    /// The same for a constructor in the signature of a module of the standard library.
    Exposed,
    /// The same for a constructor that a module in an expression may declare.
    Inner,
    /// A type that may be a tuple.
    Shape,
    /// The constructor of a record, a `.`, and a field that is `mutable` in some type.
    Cell,
}

impl Space {
    #[must_use]
    pub fn key(self, name: &str) -> String {
        let space = match self {
            Self::Value => 'm',
            Self::Symbol => 'v',
            Self::Type => 't',
            Self::Field => 'f',
            Self::Constructor => 'c',
            Self::Exposed => 'e',
            Self::Inner => 'i',
            Self::Shape => 's',
            Self::Cell => 'x',
        };
        format!("{space} {name}")
    }
}

/// More aliases or includes in a row than this are a cycle.
const HOPS_MAX: usize = 32;

fn is_value(kind: &NameKind) -> bool {
    matches!(kind, NameKind::Function { .. } | NameKind::Value)
}

impl NameEnv {
    /// The first of `keys` that `module` has, or that a module it includes has.
    fn label_entry(&self, module: &ModulePath, keys: &[String], hops: usize) -> Option<&LabelType> {
        let entry = self.modules.get(module)?;
        if let Some(own) = keys.iter().find_map(|k| entry.labels.get(k)) {
            return Some(own);
        }
        let hops = hops.checked_sub(1)?;
        let mut includes = entry.includes.iter().rev();
        includes.find_map(|inc| self.label_entry(inc, keys, hops))
    }

    /// The module that `path` names, through the aliases of other modules.
    #[must_use]
    pub fn unaliased(&self, path: &ModulePath) -> Option<ModulePath> {
        let mut cur = path.clone();
        for _ in 0..HOPS_MAX {
            if self.has_module(&cur) {
                return Some(cur);
            }
            cur = (1..cur.0.len()).rev().find_map(|n| {
                let head = ModulePath(cur.0[..n].to_vec());
                let is_module = |k: &NameKind| matches!(k, NameKind::Module);
                let alias = self.lookup_public_kind(&head, &cur.0[n], is_module)?;
                let mut next = ModulePath::from_dotted(&alias.symbol);
                next.0.extend(cur.0[n + 1..].iter().cloned());
                Some(next)
            })?;
        }
        None
    }

    /// The type that the signature of `module` gives to the value `name`.
    #[must_use]
    pub fn declared_labels(&self, module: &ModulePath, name: &str) -> Option<&LabelType> {
        let entry = self.modules.get(module)?;
        entry.labels.get(&Space::Value.key(name))
    }

    /// The type of the value `n`, found in `module`.
    #[must_use]
    pub fn value_labels(&self, module: &ModulePath, n: &ExportedName) -> LabelType {
        let keys = [Space::Value.key(&n.name), Space::Symbol.key(&n.symbol)];
        self.label_entry(module, &keys, HOPS_MAX)
            .or_else(|| self.symbol_labels(&n.symbol))
            .cloned()
            .unwrap_or(LabelType::Unknown)
    }

    /// The type of the value whose symbol is `symbol`.
    #[must_use]
    pub fn symbol_labels(&self, symbol: &str) -> Option<&LabelType> {
        let key = Space::Symbol.key(symbol);
        self.modules.values().find_map(|e| e.labels.get(&key))
    }

    /// The type of `field` of the record type whose symbol is `record`.
    #[must_use]
    pub fn field_labels(&self, record: &str, field: &str) -> Option<&LabelType> {
        let key = Space::Field.key(&format!("{record}.{field}"));
        self.modules.values().find_map(|e| e.labels.get(&key))
    }

    /// The type that [`LabelType::Name`] stands for, if one of the modules `from` has it.
    #[must_use]
    pub fn named_labels(&self, space: Space, from: &[ModulePath], name: &str) -> Option<LabelType> {
        from.iter().find_map(|m| {
            let m = self.unaliased(m)?;
            if space == Space::Value {
                let n = self.lookup_public_kind(&m, name, is_value)?;
                return Some(self.value_labels(&m, n));
            }
            self.label_entry(&m, &[space.key(name)], HOPS_MAX).cloned()
        })
    }
}
