//! The base of the type inference of a frontend whose lowering chooses an operation by the
//! type of its operands (ADR 0303).
//!
//! An inference walks the CST once before the lowering, unifies types over a [`Subst`],
//! and never reports a type error: types that do not unify become [`Ty::Undetermined`]
//! ([`unify_or_undetermined`]). Its result is a [`TypeTable`], which gives the type of an
//! expression from its position, so that the lowering does not have to pass types around.

use crate::peghs::CstNode;
use crate::types::{Subst, Ty, unify};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The position of an expression in its source file: the offsets of its start and end.
pub type Place = (usize, usize);

/// The position of `node`.
#[must_use]
pub fn place_of(node: &CstNode) -> Place {
    (node.span.start.offset, node.span.end.offset)
}

/// The types of the expressions of one source file, by position.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypeTable {
    types: HashMap<Place, Ty>,
    conversions: HashSet<Place>,
    /// The expressions whose value gets another form.
    changes: HashMap<Place, Change>,
    by_name: HashMap<Place, bool>,
    /// The type arguments of the calls, by the end and the name of the function.
    calls: HashMap<(usize, String), BTreeMap<String, Ty>>,
    /// The calls of overloaded functions, by the end of the name of the function.
    overloads: HashMap<usize, Overload>,
    /// The operations that are chosen by type, whose type the inference did not determine.
    pub undetermined: Vec<UndeterminedPlace>,
    /// The errors that a frontend reports instead of lowering the file: `<line>:<column>: <why>`.
    pub errors: Vec<String>,
}

/// The value of an expression that has the form of the type `from` where its context needs the form
/// of the type `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub line: usize,
    pub column: usize,
    pub from: Ty,
    pub to: Ty,
}

/// What an inference found for a call of an overloaded function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overload {
    /// The one definition that takes the arguments, by its name.
    Chosen(String),
    /// No definition takes the arguments.
    Missing,
    /// The types do not tell which definition is called.
    Ambiguous,
}

/// An operation that is chosen by type, whose type the inference did not determine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndeterminedPlace {
    pub line: usize,
    pub column: usize,
    pub operation: String,
    /// The type as far as it is known.
    pub ty: Ty,
    /// Why the type is not known.
    pub cause: String,
}

impl TypeTable {
    /// Record that the expression at `place` has the type `ty`; a later record wins.
    pub fn record(&mut self, place: Place, ty: Ty) {
        self.types.insert(place, ty);
    }

    /// Record that the expression at `place` is converted to the type its context needs.
    pub fn record_conversion(&mut self, place: Place) {
        self.conversions.insert(place);
    }

    /// Record that the value of the expression at `place`, which starts at `node`, changes its form
    /// from that of `from` to that of `to`.
    pub fn record_change(&mut self, place: Place, node: &CstNode, from: Ty, to: Ty) {
        let start = &node.span.start;
        let change = Change {
            line: start.line,
            column: start.column,
            from,
            to,
        };
        self.record_change_at(place, change);
    }

    /// Record the change of the value of the expression at `place`.
    pub fn record_change_at(&mut self, place: Place, change: Change) {
        self.changes.insert(place, change);
    }

    /// Forget the conversion and the change of the expression at `place`, which is inferred again.
    pub fn forget(&mut self, place: Place) {
        self.conversions.remove(&place);
        self.changes.remove(&place);
    }

    /// How the value of the expression at `place` changes its form, if it does.
    #[must_use]
    pub fn change(&self, place: Place) -> Option<&Change> {
        self.changes.get(&place)
    }

    /// Record that the argument at `place` is given by name (ADR 0298), or, when `known` does not
    /// hold, that the callee is not known and a function with its name takes arguments by name.
    pub fn record_by_name(&mut self, place: Place, known: bool) {
        self.by_name.insert(place, known);
    }

    /// What [`Self::record_by_name`] recorded for the argument at `place`.
    #[must_use]
    pub fn by_name(&self, place: Place) -> Option<bool> {
        self.by_name.get(&place).copied()
    }

    /// Record the type arguments of a call of the function `name`, which ends at `end`.
    pub fn record_call(&mut self, end: usize, name: &str, types: BTreeMap<String, Ty>) {
        self.calls.insert((end, name.to_owned()), types);
    }

    /// The type arguments of the call of the function `name`, which ends at `end`.
    #[must_use]
    pub fn call(&self, end: usize, name: &str) -> Option<&BTreeMap<String, Ty>> {
        self.calls.get(&(end, name.to_owned()))
    }

    /// Record what the overloaded function whose name ends at `end` means.
    pub fn record_overload(&mut self, end: usize, overload: Overload) {
        self.overloads.insert(end, overload);
    }

    /// What [`Self::record_overload`] recorded for the function whose name ends at `end`.
    #[must_use]
    pub fn overload(&self, end: usize) -> Option<&Overload> {
        self.overloads.get(&end)
    }

    /// The type of the expression at `place`, when the table has one.
    #[must_use]
    pub fn get(&self, place: Place) -> Option<&Ty> {
        self.types.get(&place)
    }

    /// Whether the expression at `place` is converted to the type its context needs.
    #[must_use]
    pub fn is_converted(&self, place: Place) -> bool {
        self.conversions.contains(&place)
    }

    /// The table with the solutions of `s` applied to every type.
    #[must_use]
    pub fn solved(mut self, s: &Subst) -> Self {
        for t in self.types.values_mut() {
            *t = s.apply(t);
        }
        for u in &mut self.undetermined {
            u.ty = s.apply(&u.ty);
        }
        for c in self.changes.values_mut() {
            c.from = s.apply(&c.from);
            c.to = s.apply(&c.to);
        }
        self
    }
}

/// Whether every part of `ty` is known: no metavariable, no type variable, and nothing
/// undetermined.
#[must_use]
pub fn is_determined(ty: &Ty) -> bool {
    match ty {
        Ty::Con(_) | Ty::Lit(_) => true,
        Ty::Var(_) | Ty::Meta(_) | Ty::Undetermined => false,
        Ty::App(f, a) => is_determined(f) && is_determined(a),
        Ty::Pi { dom, cod, .. } => is_determined(dom) && is_determined(cod),
    }
}

/// Unify `a` with `b`. The result is their common type, or [`Ty::Undetermined`] when they
/// do not unify; the inference goes on with it.
pub fn unify_or_undetermined(s: &mut Subst, a: &Ty, b: &Ty) -> Ty {
    match unify(s, a, b) {
        Ok(()) if s.shallow(a) == Ty::Undetermined => s.shallow(b),
        Ok(()) => s.shallow(a),
        Err(_) => Ty::Undetermined,
    }
}

/// The unsolved metavariables of `ty`, in order of first occurrence.
pub fn free_metas(s: &Subst, ty: &Ty, out: &mut Vec<u32>) {
    match s.shallow(ty) {
        Ty::Meta(m) if !out.contains(&m) => out.push(m),
        Ty::App(f, a) => {
            free_metas(s, &f, out);
            free_metas(s, &a, out);
        }
        Ty::Pi { dom, cod, .. } => {
            free_metas(s, &dom, out);
            free_metas(s, &cod, out);
        }
        _ => {}
    }
}

/// A type with the type variables `vars` that every use replaces by fresh ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scheme {
    pub vars: Vec<String>,
    pub ty: Ty,
}

impl Scheme {
    /// The scheme of a type that every use shares.
    #[must_use]
    pub fn mono(ty: Ty) -> Self {
        Self {
            vars: Vec::new(),
            ty,
        }
    }

    /// `ty` with its unsolved metavariables outside `fixed` turned into type variables.
    #[must_use]
    pub fn generalize(s: &Subst, ty: &Ty, fixed: &BTreeSet<u32>) -> Self {
        let mut metas = Vec::new();
        free_metas(s, ty, &mut metas);
        metas.retain(|m| !fixed.contains(m));
        let names: BTreeMap<u32, String> = metas.iter().map(|m| (*m, format!("'{m}"))).collect();
        Self {
            vars: names.values().cloned().collect(),
            ty: replace_metas(&s.apply(ty), &names),
        }
    }

    /// The type of one use, with fresh metavariables for the variables.
    pub fn instantiate(&self, s: &mut Subst) -> Ty {
        if self.vars.is_empty() {
            return self.ty.clone();
        }
        let map = self.vars.iter().map(|v| (v.clone(), s.fresh())).collect();
        self.ty.subst_vars(&map)
    }
}

fn replace_metas(ty: &Ty, names: &BTreeMap<u32, String>) -> Ty {
    match ty {
        Ty::Meta(m) => names.get(m).map_or(Ty::Meta(*m), |n| Ty::var(n)),
        Ty::App(f, a) => Ty::app(replace_metas(f, names), replace_metas(a, names)),
        Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } => Ty::Pi {
            name: name.clone(),
            implicit: *implicit,
            quantity: *quantity,
            dom: Box::new(replace_metas(dom, names)),
            cod: Box::new(replace_metas(cod, names)),
        },
        t => t.clone(),
    }
}

/// How the values of a declared type are built, over its type parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataType {
    pub params: Vec<String>,
    /// The constructors in declaration order.
    pub cases: Vec<DataCase>,
    pub display: Display,
}

/// What the text that a language makes of a value depends on besides the constructors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Display {
    /// The type is a record, whose text has the names of the fields.
    pub is_record: bool,
    /// The constructors are private.
    pub is_private: bool,
    /// The program defines the text of the values.
    pub has_own_text: bool,
    /// The program defines the text that shows the structure of the values.
    pub has_own_layout: bool,
}

/// A constructor of a [`DataType`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataCase {
    pub name: String,
    pub symbol: String,
    pub tag: u32,
    /// The names and the types of the fields; a field without a name has an empty one.
    pub fields: Vec<(String, Ty)>,
}

impl DataType {
    /// The constructors for the type arguments `args`, or `None` when their number differs
    /// from that of the parameters.
    #[must_use]
    pub fn cases_for(&self, args: &[&Ty]) -> Option<Vec<DataCase>> {
        if args.len() != self.params.len() {
            return None;
        }
        let map: BTreeMap<String, Ty> = self
            .params
            .iter()
            .cloned()
            .zip(args.iter().map(|&a| a.clone()))
            .collect();
        let of_case = |c: &DataCase| DataCase {
            fields: c
                .fields
                .iter()
                .map(|(n, t)| (n.clone(), t.subst_vars(&map)))
                .collect(),
            ..c.clone()
        };
        Some(self.cases.iter().map(of_case).collect())
    }
}

/// The result of the inference of a program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inference {
    /// The table of each input, in the order of the inputs.
    pub tables: Vec<TypeTable>,
    /// The types whose values are compared and shown by their structure.
    pub data: BTreeMap<String, DataType>,
    /// The type parameters of each function whose types the function needs when it runs.
    pub needs: BTreeMap<String, Vec<String>>,
    /// The type parameters of each class, and the types that it extends.
    pub classes: BTreeMap<String, (Vec<String>, Vec<Ty>)>,
    /// The path of the first input, which has the entry point.
    pub first_input: String,
    /// The types that the inputs declare, for a frontend that tests the types of values.
    pub runtime_types: BTreeMap<String, RuntimeType>,
}

/// A declared type as the runtime of the language sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeType {
    /// The name that the runtime gives the type.
    pub name: String,
    pub kind: RuntimeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    /// A class or an interface.
    Class {
        allows_null: bool,
    },
    Record,
    /// `is_shown` tells that a message names the type, and not the type of a case.
    Union {
        is_shown: bool,
    },
    /// `is_int` tells that the values are those of the integers of 32 bits.
    Enum {
        is_int: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_that_do_not_unify_are_undetermined() {
        let mut s = Subst::new();
        let m = s.fresh();
        let int = Ty::con("int");
        assert_eq!(unify_or_undetermined(&mut s, &m, &int), int);
        assert_eq!(
            unify_or_undetermined(&mut s, &m, &Ty::con("string")),
            Ty::Undetermined
        );
        assert_eq!(s.apply(&m), int);
        assert_eq!(unify_or_undetermined(&mut s, &Ty::Undetermined, &int), int);
    }

    #[test]
    fn a_scheme_gives_every_use_its_own_types() {
        let mut s = Subst::new();
        let (a, fixed) = (s.fresh(), s.fresh());
        let ty = Ty::arrow(a, fixed.clone());
        let scheme = Scheme::generalize(&s, &ty, &BTreeSet::from([1]));
        assert_eq!(scheme.vars.len(), 1);
        let used = scheme.instantiate(&mut s);
        unify(&mut s, &used, &Ty::arrow(Ty::con("int"), Ty::con("bool"))).unwrap();
        let again = scheme.instantiate(&mut s);
        assert_eq!(
            s.apply(&again),
            Ty::arrow(Ty::Meta(3), Ty::con("bool")),
            "the fixed metavariable is shared"
        );
        assert_eq!(s.apply(&fixed), Ty::con("bool"));
    }

    #[test]
    fn the_table_applies_the_solutions() {
        let mut s = Subst::new();
        let m = s.fresh();
        let mut table = TypeTable::default();
        table.record((3, 4), m.clone());
        table.record_conversion((3, 4));
        unify(&mut s, &m, &Ty::con("float")).unwrap();
        let table = table.solved(&s);
        assert_eq!(table.get((3, 4)), Some(&Ty::con("float")));
        assert_eq!(table.get((3, 5)), None);
        assert!(table.is_converted((3, 4)) && !table.is_converted((3, 5)));
    }

    #[test]
    fn a_type_is_determined_when_all_its_parts_are() {
        let list = |t| Ty::app(Ty::con("list"), t);
        assert!(is_determined(&list(Ty::con("int"))));
        for t in [Ty::Undetermined, Ty::Meta(0), Ty::var("'a")] {
            assert!(!is_determined(&list(t)));
        }
    }
}
