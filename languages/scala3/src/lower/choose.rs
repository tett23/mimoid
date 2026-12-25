//! The operations that are chosen by the types that the inference found (ADR 0305, 3).

use super::{
    LowerCtx, TAG_CONS, TAG_NIL, TAG_NONE, TAG_SOME, TAG_TUPLE2, TAG_TUPLE3, TAG_TUPLE4, TypedExpr,
    combine_infix, is_library_class, promote_if_needed,
};
use crate::classes::{
    ClassKind, ScalaClassMeta, TAG_INST, is_throwable, linearized_ancestors, vt_call_or,
    vt_key_method,
};
use crate::runtime::{double_text, float_text, is_null, single, string_equals, string_text};
use crate::typeck::decls::object_type;
use crate::typeck::infer::place_of_matched;
use crate::typeck::infer::{BIG_INT, RANGE, VECTOR, element_of, is_integral, is_real, promoted};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::infer::{DataCase, Place, TypeTable, is_determined, place_of};
use mimoid_lang_common::ir::{
    app, bool_lit, call_closure, case_expr, if_else, int, let_in, prim, simple_fn, str_lit, var,
};
use mimoid_lang_common::names::{derived_symbol, symbol_name};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use mimoid_lang_common::width;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// The functions of a file that compare or write the values of one type, by the type.
pub(super) type TypeFunctions = Rc<RefCell<BTreeMap<(Relation, String), String>>>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Relation {
    Equality,
    Text,
    /// The values as an `Any`: what it holds beside the value.
    Any,
}

/// How the values of a type are compared and written.
pub(super) enum Shape {
    /// An `Any`.
    Any,
    Integer,
    Boolean,
    Char,
    Real,
    /// A `Float`.
    Single,
    Text,
    /// A value of a type parameter whose type is known when the program runs.
    Param(String),
    Unit,
    Null,
    /// The type without values.
    Nothing,
    /// An array or a function, which is equal only to itself.
    Identity,
    List(Ty),
    Vector(Ty),
    Range,
    Data {
        cases: Vec<DataCase>,
        /// The classes that a value can be an instance of.
        instances: Vec<String>,
    },
}

/// The number of types that one operation may need. A type that contains itself with ever larger
/// arguments has no end.
const MAX_TYPES: usize = 100;

pub(super) fn concat(parts: impl IntoIterator<Item = FrontendExpr>) -> FrontendExpr {
    parts
        .into_iter()
        .reduce(|a, b| prim(PrimOp::Append, vec![a, b]))
        .unwrap_or_else(|| str_lit(""))
}

/// The low 32 bits of `e` as an `Int`.
fn wrap(e: FrontendExpr) -> FrontendExpr {
    match e {
        FrontendExpr::IntLit(n) => int(i64::from(n as i32)),
        e => width::wrap(32, true, e),
    }
}

/// `cond && rest`
fn and(cond: FrontendExpr, rest: FrontendExpr) -> FrontendExpr {
    match rest {
        FrontendExpr::BoolLit(true) => cond,
        rest => if_else(cond, rest, bool_lit(false)), // default: `&&`
    }
}

fn not(e: FrontendExpr) -> FrontendExpr {
    if_else(e, bool_lit(false), bool_lit(true)) // default: `!`
}

fn con(name: &str) -> Ty {
    Ty::con(name)
}

/// The symbol of the class or the object with the type name `name`.
fn class_of(name: &str) -> &str {
    name.strip_suffix('$').unwrap_or(name)
}

fn defines(meta: &ScalaClassMeta, name: &str) -> bool {
    meta.methods
        .iter()
        .any(|m| m.name == name && !m.is_abstract && (name != "equals" || m.takes_any))
}

impl TypedExpr {
    /// The type of the value, or `Undetermined`. A name in `ty` can be a guess, so only those that
    /// the lowering sets when it knows them count.
    pub(super) fn known_type(&self) -> Ty {
        if self.full != Ty::Undetermined {
            return self.full.clone();
        }
        if self.is_float {
            return con("Double");
        }
        if self.is_text() {
            return con("String");
        }
        match self.ty.head_con() {
            Some("Boolean" | "Char" | "Null" | "Double") => self.ty.clone(),
            _ => Ty::Undetermined,
        }
    }
}

/// Whether nothing tells the type of the value.
pub(super) fn is_unknown(e: &TypedExpr) -> bool {
    e.known_type() == Ty::Undetermined && !super::is_not_scalar(e)
}

impl LowerCtx {
    /// `e` with the type that the inference found for the expression at `place`. Where the type
    /// is not known, `e` keeps what the lowering knows about it.
    pub(super) fn typed(&mut self, place: Place, e: TypedExpr) -> TypedExpr {
        let Some(table) = self.type_table() else {
            return e;
        };
        if let Some(change) = table.change(place).cloned() {
            return self.changed(e, &change);
        }
        if table.is_converted(place) {
            if table.get(place) == Some(&con(BIG_INT)) {
                return self.big_int(e);
            }
            if e.is_float {
                return e;
            }
            if table.get(place) == Some(&con("Float")) {
                return self.single_of(e);
            }
            let expr = promote_if_needed(e.expr, false, true);
            return self.of_type(TypedExpr::float(expr), &con("Double"));
        }
        match table.get(place) {
            Some(ty) => self.of_type(e, ty),
            None => e,
        }
    }

    /// The types of the file. The files of the embedded library have an inference of their own.
    pub(super) fn type_table(&self) -> Option<&TypeTable> {
        let base = crate::stdlib::STDLIB_INPUT_BASE;
        let index = self.input_index.checked_sub(base);
        let tables = &self.env.inference.tables;
        tables.get(index.unwrap_or(self.input_index))
    }

    pub(super) fn typed_node(&mut self, node: &CstNode, e: TypedExpr) -> TypedExpr {
        self.typed(place_of(node), e)
    }

    /// `e` as the value of the first `count` names of a path that starts at `node`. The `ends` are
    /// the ends of the names.
    pub(super) fn typed_part(
        &mut self,
        node: &CstNode,
        ends: &[usize],
        count: usize,
        e: TypedExpr,
    ) -> TypedExpr {
        match count.checked_sub(1).and_then(|i| ends.get(i)) {
            Some(end) => self.typed((node.span.start.offset, *end), e),
            None => e,
        }
    }

    /// The type of `node` that the inference recorded.
    pub(super) fn type_at(&self, node: &CstNode) -> Option<&Ty> {
        let table = self.type_table()?;
        table.get(place_of(node))
    }

    /// The type of the value that the clauses starting with `first` match.
    pub(super) fn matched_type(&self, first: &CstNode) -> Ty {
        let table = self.type_table();
        (table.and_then(|t| t.get(place_of_matched(first)))).map_or(Ty::Undetermined, Ty::clone)
    }

    /// Whether the inference recorded the type of `place`.
    pub(super) fn is_typed(&self, place: Place) -> bool {
        let table = self.type_table();
        table.is_some_and(|t| t.get(place).is_some())
    }

    pub(super) fn is_converted(&self, node: &CstNode) -> bool {
        let table = self.type_table();
        table.is_some_and(|t| t.is_converted(place_of(node)))
    }

    /// `e` with what the type `ty` says about it.
    pub(super) fn of_type(&self, e: TypedExpr, ty: &Ty) -> TypedExpr {
        if matches!(ty, Ty::Pi { .. }) {
            return TypedExpr {
                is_fn: true,
                full: ty.clone(),
                ..e
            };
        }
        if self.is_told_param(ty) {
            return TypedExpr {
                full: ty.clone(),
                ..e
            };
        }
        let Some(head) = ty.head_con().filter(|h| *h != "Nothing") else {
            return e;
        };
        if head == "Any" {
            return TypedExpr {
                full: ty.clone(),
                ..TypedExpr::scalar(e.expr)
            };
        }
        // The lowering knows the form of the value.
        if e.is_float && !is_real(ty) || e.is_text() && head != "String" {
            return e;
        }
        let class = Some(class_of(head))
            .filter(|c| !is_library_class(c) && self.class_metas.contains_key(*c));
        // The class of an instance that was just made can be narrower than its type.
        let narrower = e.class_sym.as_deref().is_some_and(|own| {
            class.is_none_or(|c| {
                linearized_ancestors(own, &self.class_metas)
                    .iter()
                    .any(|a| a == c)
            })
        });
        let named = class.is_some() || !matches!(head, "Any" | "Unit" | "Null");
        let keeps = narrower || !named || e.ty != Ty::Undetermined && !is_determined(ty);
        TypedExpr {
            is_float: e.is_float || is_real(ty),
            is_array: e.is_array || head == "Array",
            is_str: e.is_str || head == "String",
            class_sym: if narrower {
                e.class_sym
            } else {
                class.map(str::to_owned)
            },
            ty: if keeps { e.ty } else { source_type(ty) },
            full: ty.clone(),
            ..e
        }
    }

    /// The type under which both an `a` and a `b` are compared. Where one of them is not known, the
    /// other does not tell how both are built.
    fn join(&self, a: &Ty, b: &Ty) -> Option<Ty> {
        let is = |t: &Ty, names: [&str; 2]| names.iter().any(|n| *t == con(n));
        if *a == Ty::Undetermined || *b == Ty::Undetermined {
            // An empty collection has no elements to compare.
            let is_empty = [a, b].contains(&&con("Nothing"));
            return Some(if is_empty {
                con("Nothing")
            } else {
                Ty::Undetermined
            });
        }
        if a == b || is(b, ["Nothing", "Null"]) {
            return Some(a.clone());
        }
        if is(a, ["Nothing", "Null"]) {
            return Some(b.clone());
        }
        let ((ha, xs), (hb, ys)) = (a.spine(), b.spine());
        let (ca, cb) = (ha.head_con()?, hb.head_con()?);
        if ca == cb && xs.len() == ys.len() {
            let args = xs.into_iter().zip(ys).map(|(x, y)| self.join(x, y));
            return Some(Ty::apps(ha.clone(), args.collect::<Option<_>>()?));
        }
        let extends = |c: &str, p: &str| {
            linearized_ancestors(class_of(c), &self.class_metas)
                .iter()
                .any(|a| a == class_of(p))
        };
        if extends(ca, cb) {
            Some(b.clone())
        } else if extends(cb, ca) {
            Some(a.clone())
        } else {
            None
        }
    }

    /// `l op r` for the operators that are chosen by the types of both sides.
    pub(super) fn infix(&mut self, l: TypedExpr, op: &str, r: TypedExpr) -> Option<TypedExpr> {
        if let Some(value) = self.big_infix(&l, op, &r) {
            return Some(value);
        }
        let (l, r) = if matches!(op, "==" | "!=") {
            let (l, r) = self.same_forms(l, r);
            self.same_collections(l, r)
        } else {
            (l, r)
        };
        let (a, b) = (l.known_type(), r.known_type());
        if op == "+" && (a == con("String") || b == con("String")) {
            let parts = [self.text_for("+", l), self.text_for("+", r)];
            return Some(TypedExpr::text(concat(parts)));
        }
        if matches!(op, "==" | "!=")
            && ![&a, &b].contains(&&con("Null"))
            && let Some(ty) = self.join(&a, &b)
            && matches!(
                self.shape(Relation::Equality, &ty),
                Some(
                    Shape::Any
                        | Shape::Param(_)
                        | Shape::List(_)
                        | Shape::Vector(_)
                        | Shape::Range
                        | Shape::Data { .. }
                        | Shape::Identity
                )
            )
            && self.is_known(Relation::Equality, &ty)
        {
            let same = self.equal(&ty, l.expr, r.expr);
            return Some(TypedExpr::boolean(if op == "==" {
                same
            } else {
                not(same)
            }));
        }
        if a == con("Boolean") && a == b && matches!(op, "&" | "|" | "^") {
            let (x, y) = (self.fresh.fresh("_x"), self.fresh.fresh("_y"));
            let body = match op {
                "&" => and(var(&x), var(&y)),
                "|" => if_else(var(&x), bool_lit(true), var(&y)),
                _ => if_else(var(&x), not(var(&y)), var(&y)),
            };
            let expr = let_in(x, l.expr, let_in(y, r.expr, body));
            return Some(TypedExpr::boolean(expr));
        }
        if self.needs_type(&l, op, &r) {
            return Some(self.undetermined(op, vec![l, r]));
        }
        let (l, r) = self.as_singles(l, r);
        if l.is_single() && r.is_single() {
            let value = combine_infix(l, op, r)?;
            return Some(if value.is_float {
                TypedExpr::single(single(value.expr))
            } else {
                value
            });
        }
        let ty = match promoted(&a, &b).filter(is_integral) {
            Some(ty) if ["+", "-", "*", "/", "%", "&", "|", "^"].contains(&op) => ty,
            // The type of a shift is that of its left side.
            Some(_) if ["<<", ">>", ">>>"].contains(&op) => {
                return self.shift(promoted(&a, &a)?, l, op, r);
            }
            _ => {
                let is_division = matches!(op, "/" | "%") && !l.is_float && !r.is_float;
                if is_division && !super::is_not_scalar(&l) && !super::is_not_scalar(&r) {
                    return self.checked_division(l, r, |l, r| combine_infix(l, op, r));
                }
                return combine_infix(l, op, r);
            }
        };
        let mut value = if matches!(op, "/" | "%") {
            self.checked_division(l, r, |l, r| combine_infix(l, op, r))?
        } else {
            combine_infix(l, op, r)?
        };
        if ty == con("Int") && matches!(op, "+" | "-" | "*" | "/") {
            value.expr = wrap(value.expr);
        }
        Some(self.of_type(value, &ty))
    }

    /// A shift, which uses only the low bits of the number on the right.
    fn shift(&mut self, ty: Ty, l: TypedExpr, op: &str, r: TypedExpr) -> Option<TypedExpr> {
        let is_int = ty == con("Int");
        let mask = if is_int { 31 } else { 63 };
        let count = match r.expr {
            FrontendExpr::IntLit(n) => int(n & mask),
            e => prim(PrimOp::BitAnd, vec![e, int(mask)]),
        };
        let mut l = l;
        if is_int && op == ">>>" {
            l.expr = prim(PrimOp::BitAnd, vec![l.expr, int(0xffff_ffff)]);
        }
        let mut value = combine_infix(l, op, TypedExpr::scalar(count))?;
        if is_int && op != ">>" {
            value.expr = wrap(value.expr);
        }
        Some(self.of_type(value, &ty))
    }

    /// Whether the types of the operands of `op`, which chooses by them, are not known.
    fn needs_type(&self, l: &TypedExpr, op: &str, r: &TypedExpr) -> bool {
        let null = con("Null");
        let is_null = |e: &TypedExpr| e.known_type() == null;
        let is_chosen = match op {
            "==" | "!=" => !is_null(l) && !is_null(r),
            "+" | "-" | "*" | "/" | "%" | "<" | "<=" | ">" | ">=" | "&" | "|" | "^" | "<<"
            | ">>" | ">>>" => true,
            _ => false,
        };
        let (a, b) = (l.known_type(), r.known_type());
        // The types of the parts of both sides.
        let has_unknown_part = matches!(op, "==" | "!=")
            && ![&a, &b].contains(&&Ty::Undetermined)
            && self.join(&a, &b).is_some_and(|t| !is_determined(&t));
        is_chosen && (is_unknown(l) || is_unknown(r) || has_unknown_part)
    }

    /// The code for the operation `op` on the values `args`, of which one has a type that is not
    /// known: it computes them and stops (ADR 0305, 6).
    pub(super) fn undetermined(&mut self, op: &str, args: Vec<TypedExpr>) -> TypedExpr {
        let (line, column) = self.operation_at;
        let stop = self.stop(&format!(
            "{line}:{column}: cannot determine the type for `{op}`"
        ));
        let lets = args.into_iter().map(|e| (self.fresh.fresh("_u"), e.expr));
        TypedExpr::scalar(super::bind_all(lets.collect(), stop))
    }

    /// Say that the next operation is at `node`.
    pub(super) fn operate_at(&mut self, node: &CstNode) {
        self.operation_at = (node.span.start.line, node.span.start.column);
    }

    /// `-e`
    pub(super) fn negated(&self, e: TypedExpr) -> TypedExpr {
        if e.is_float {
            let expr = prim(PrimOp::FNeg, vec![e.expr.clone()]);
            return TypedExpr { expr, ..e };
        }
        if e.class_sym.as_deref() == Some(BIG_INT) {
            return TypedExpr::inst(app(format!("{BIG_INT}__negated"), vec![e.expr]), BIG_INT);
        }
        let ty = e.known_type();
        let value = prim(PrimOp::Neg, vec![e.expr]);
        match promoted(&ty, &ty) {
            Some(ty) if ty == con("Int") => self.of_type(TypedExpr::scalar(wrap(value)), &ty),
            Some(ty) => self.of_type(TypedExpr::scalar(value), &ty),
            None => TypedExpr::scalar(value),
        }
    }

    /// `a.equals(b)` for a value whose class can be compared, or `None`.
    pub(super) fn equals_method(&mut self, a: &TypedExpr, b: &TypedExpr) -> Option<TypedExpr> {
        let (x, y) = (a.known_type(), b.known_type());
        // An `equals` for another type than `Any` is a method like any other.
        let is_other = a.class_sym.as_deref().is_some_and(|class| {
            let ancestors = linearized_ancestors(class, &self.class_metas);
            let mut metas = ancestors.iter().filter_map(|c| self.class_metas.get(c));
            metas.any(|m| m.methods.iter().any(|m| m.name == "equals" && !m.takes_any))
        });
        if is_other && y != con("Any") {
            return None;
        }
        if [&x, &y]
            .iter()
            .any(|t| **t == con("Any") || self.is_told_param(t))
        {
            return Some(self.any_equals(a.clone(), b.clone()));
        }
        if [&x, &y].iter().any(|t| promoted(t, t).is_some()) {
            return None;
        }
        self.infix(a.clone(), "==", b.clone())
            .filter(|_| self.join(&x, &y).is_some())
    }

    /// The lists of two collections of different classes, which can have the same elements.
    fn same_collections(&self, l: TypedExpr, r: TypedExpr) -> (TypedExpr, TypedExpr) {
        let (a, b) = (l.known_type(), r.known_type());
        let list = |t: &Ty| {
            let is_list = matches!(t.head_con(), Some("List" | RANGE | VECTOR));
            element_of(t).filter(|_| is_list)
        };
        let (Some(x), Some(y)) = (list(&a), list(&b)) else {
            return (l, r);
        };
        if a.head_con() == b.head_con() {
            return (l, r);
        }
        (self.list_from(l, &a, x), self.list_from(r, &b, y))
    }

    /// The list of the elements, which have the type `item`, of the collection `e`.
    pub(super) fn list_from(&self, e: TypedExpr, ty: &Ty, item: Ty) -> TypedExpr {
        let list = match ty.head_con() {
            Some(class @ (RANGE | VECTOR)) => app(format!("{class}__toList"), vec![e.expr]),
            _ => e.expr,
        };
        self.of_type(TypedExpr::scalar(list), &Ty::app(con("List"), item))
    }

    /// The string that `toString` gives for a value.
    pub(super) fn text(&mut self, e: TypedExpr) -> FrontendExpr {
        self.text_for("toString", e)
    }

    /// The text of `e` for the operation `op`.
    fn text_for(&mut self, op: &str, e: TypedExpr) -> FrontendExpr {
        match self.known_text(&e) {
            Some(text) => text,
            None => self.undetermined(op, vec![e]).expr,
        }
    }

    /// The text of a value whose type is known.
    pub(super) fn known_text(&mut self, e: &TypedExpr) -> Option<FrontendExpr> {
        let mut ty = e.known_type();
        if ty == Ty::Undetermined {
            ty = Ty::Con(e.class_sym.clone()?);
        }
        self.is_known(Relation::Text, &ty)
            .then(|| self.text_of(&ty, e.expr.clone()))
    }

    // ---- The values of a type ------------------------------------------------------

    pub(super) fn shape(&self, relation: Relation, ty: &Ty) -> Option<Shape> {
        if matches!(ty, Ty::Pi { .. }) {
            return (relation == Relation::Equality).then_some(Shape::Identity);
        }
        if let Ty::Var(name) = ty {
            return self.is_told_param(ty).then(|| Shape::Param(name.clone()));
        }
        let case = |tag: u32, name: &str, fields: &[&Ty]| DataCase {
            name: name.to_owned(),
            symbol: name.to_owned(),
            tag,
            fields: fields
                .iter()
                .map(|t| (String::new(), (*t).clone()))
                .collect(),
        };
        let data = |cases| Shape::Data {
            cases,
            instances: Vec::new(),
        };
        let (head, args) = ty.spine();
        let name = head.head_con()?;
        Some(match (name, &args[..]) {
            ("Any", []) => Shape::Any,
            ("|", [a, b]) => {
                let (
                    Shape::Data {
                        mut cases,
                        mut instances,
                    },
                    Shape::Data {
                        cases: others,
                        instances: more,
                    },
                ) = (self.shape(relation, a)?, self.shape(relation, b)?)
                else {
                    return None;
                };
                cases.extend(others);
                cases.sort_by_key(|c| c.tag);
                cases.dedup_by_key(|c| c.tag);
                instances.extend(more);
                Shape::Data { cases, instances }
            }
            ("Boolean", []) => Shape::Boolean,
            ("Char", []) => Shape::Char,
            ("String", []) => Shape::Text,
            ("Unit", []) => Shape::Unit,
            ("Null", []) => Shape::Null,
            ("Nothing", []) => Shape::Nothing,
            ("Array", [_]) if relation == Relation::Equality => Shape::Identity,
            ("List", [item]) => Shape::List((*item).clone()),
            (VECTOR, [item]) => Shape::Vector((*item).clone()),
            (RANGE, []) => Shape::Range,
            ("Option", [item]) => data(vec![
                case(TAG_NONE, "None", &[]),
                case(TAG_SOME, "Some", &[item]),
            ]),
            ("_Tuple2", [_, _]) => data(vec![case(TAG_TUPLE2, name, &args)]),
            ("_Tuple3", [_, _, _]) => data(vec![case(TAG_TUPLE3, name, &args)]),
            ("_Tuple4", [_, _, _, _]) => data(vec![case(TAG_TUPLE4, name, &args)]),
            _ if is_integral(ty) => Shape::Integer,
            ("Float", []) => Shape::Single,
            _ if is_real(ty) => Shape::Real,
            _ => {
                let meta = self.class_metas.get(class_of(name))?;
                let cases = self.env.inference.data.get(name)?.cases_for(&args)?;
                // The `case class` would need the method of a class that it extends.
                let inherits = |c: &DataCase| {
                    self.owner(c)
                        .is_none_or(|owner| self.inherits_method(owner, relation))
                };
                if cases.iter().any(inherits) {
                    return None;
                }
                let instances = !matches!(meta.kind, ClassKind::CaseClass | ClassKind::Enum);
                Shape::Data {
                    cases,
                    instances: if instances {
                        vec![meta.symbol.clone()]
                    } else {
                        Vec::new()
                    },
                }
            }
        })
    }

    /// The `case class` or the `enum` of a constructor of the program.
    pub(super) fn owner(&self, case: &DataCase) -> Option<&ScalaClassMeta> {
        self.class_metas.get(&case.symbol).or_else(|| {
            self.class_metas
                .values()
                .find(|m| m.enum_cases.iter().any(|(c, ..)| *c == case.symbol))
        })
    }

    /// Whether the text or the equality of `owner` is a method of a class that it extends.
    fn inherits_method(&self, owner: &ScalaClassMeta, relation: Relation) -> bool {
        let name = method_of(relation);
        !defines(owner, name)
            && !(relation == Relation::Text && is_throwable(&owner.symbol, &self.class_metas))
            && linearized_ancestors(&owner.symbol, &self.class_metas)
                .iter()
                .filter_map(|a| self.class_metas.get(a))
                .any(|m| defines(m, name))
    }

    /// Whether the values of `ty` and of the types inside it can be compared or written here.
    pub(super) fn is_known(&self, relation: Relation, ty: &Ty) -> bool {
        let mut seen = BTreeSet::new();
        let mut open = vec![ty.clone()];
        while let Some(t) = open.pop() {
            if seen.contains(&t) {
                continue;
            }
            if seen.len() >= MAX_TYPES {
                return false;
            }
            match self.shape(relation, &t) {
                None => return false,
                Some(Shape::List(item) | Shape::Vector(item)) => open.push(item),
                Some(Shape::Data { cases, .. }) => {
                    open.extend(cases.into_iter().flat_map(|c| c.fields).map(|(_, t)| t));
                }
                Some(_) => {}
            }
            seen.insert(t);
        }
        true
    }

    /// The call of the function that compares or writes the values of `ty`, made on its first use.
    /// The types of the type parameters in `ty` are its first arguments.
    pub(super) fn type_call(
        &mut self,
        relation: Relation,
        ty: &Ty,
        args: Vec<FrontendExpr>,
        make: impl FnOnce(&mut Self, &str) -> (Vec<String>, FrontendExpr),
    ) -> FrontendExpr {
        let ty = self.told(ty);
        let mut vars = Vec::new();
        ty.free_vars(&mut vars);
        vars.sort_unstable();
        let mut all: Vec<FrontendExpr> = vars.iter().map(|v| self.types[v].clone()).collect();
        all.extend(args);
        let key = (relation, ty.encode());
        if let Some(name) = self.type_functions.borrow().get(&key) {
            return app(name, all);
        }
        let name = self.fresh.fresh(match relation {
            Relation::Equality => "_equal",
            Relation::Text => "_text",
            Relation::Any => "_type",
        });
        // A type can contain itself, so the name is known before the function is made.
        self.type_functions.borrow_mut().insert(key, name.clone());
        let mut params: Vec<String> = vars.iter().map(|_| self.fresh.fresh("_type")).collect();
        let types = vars.into_iter().zip(params.iter().map(var)).collect();
        let outer = std::mem::replace(&mut self.types, types);
        let (own, body) = make(self, &name);
        self.types = outer;
        params.extend(own);
        self.funcs.push(simple_fn(&name, false, params, body));
        app(name, all)
    }

    pub(super) fn alternative(
        &mut self,
        case: &DataCase,
        body: impl FnOnce(&mut Self, &[String]) -> FrontendExpr,
    ) -> FrontendAlt {
        if let Some(layout) = self.cell_layout(&case.symbol) {
            return self.layout_alt(&layout, |ctx, held| {
                let fields: Vec<String> =
                    case.fields.iter().map(|_| ctx.fresh.fresh("_f")).collect();
                let lets = (fields.iter().enumerate())
                    .map(|(i, f)| (f.clone(), layout.read(i, &held[i])))
                    .collect();
                super::bind_all(lets, body(ctx, &fields))
            });
        }
        self.ctors
            .register_fixed(&case.symbol, case.tag, case.fields.len());
        let bindings: Vec<String> = case.fields.iter().map(|_| self.fresh.fresh("_f")).collect();
        let body = body(self, &bindings);
        FrontendAlt {
            tag: case.tag,
            ctor_name: case.symbol.clone(),
            bindings,
            body,
        }
    }

    /// The function of the program that compares or writes the values of `case`, with its class.
    fn own_function(&self, case: &DataCase, relation: Relation) -> Option<(String, String)> {
        let owner = self.owner(case)?;
        let name = method_of(relation);
        let function = if defines(owner, name) {
            format!("{}__{name}", owner.symbol)
        } else if relation == Relation::Text && is_throwable(&owner.symbol, &self.class_metas) {
            derived_symbol(&owner.symbol, "uncaught")
        } else {
            return None;
        };
        Some((owner.symbol.clone(), function))
    }

    /// The text of `x`, whose type `ty` is known.
    pub(super) fn text_of(&mut self, ty: &Ty, x: FrontendExpr) -> FrontendExpr {
        let Some(shape) = self.shape(Relation::Text, ty) else {
            return self.stop(" cannot determine the type of a value");
        };
        match shape {
            Shape::Integer => prim(PrimOp::IntToStr, vec![x]),
            Shape::Any => self.type_call(Relation::Text, ty, vec![x], |ctx, _| ctx.any_text()),
            Shape::Param(name) => {
                let text = self.type_field(self.types[&name].clone(), 3);
                call_closure(text, vec![x])
            }
            Shape::Boolean => if_else(x, str_lit("true"), str_lit("false")),
            Shape::Char => prim(PrimOp::CharToStr, vec![x]),
            Shape::Real => double_text(x),
            Shape::Single => float_text(x),
            Shape::Text => string_text(x),
            Shape::Unit => let_in(self.fresh.fresh("_u"), x, str_lit("()")),
            Shape::Null => let_in(self.fresh.fresh("_u"), x, str_lit("null")),
            Shape::Nothing | Shape::Identity => {
                let stop = self.stop(" cannot determine the type of a value");
                let_in(self.fresh.fresh("_u"), x, stop)
            }
            Shape::List(item) => {
                let args = vec![str_lit("List("), x];
                self.type_call(Relation::Text, ty, args, |ctx, name| {
                    ctx.list_text(name, &item)
                })
            }
            Shape::Vector(item) => {
                let list = Ty::app(con("List"), item.clone());
                let items = app(format!("{VECTOR}__toList"), vec![x]);
                let args = vec![str_lit("Vector("), items];
                self.type_call(Relation::Text, &list, args, |ctx, name| {
                    ctx.list_text(name, &item)
                })
            }
            Shape::Range => app(format!("{RANGE}__toString"), vec![x]),
            Shape::Data { cases, instances } => {
                self.type_call(Relation::Text, ty, vec![x], |ctx, _| {
                    ctx.data_text(ty, &cases, !instances.is_empty())
                })
            }
        }
    }

    /// The function that writes the rest of a list after the text before it.
    fn list_text(&mut self, name: &str, item: &Ty) -> (Vec<String>, FrontendExpr) {
        let names = ["_s", "_xs", "_h", "_t", "_h2", "_t2", "_r"];
        let [s, xs, h, t, h2, t2, r] = names.map(|n| self.fresh.fresh(n));
        let head = self.text_of(item, var(&h));
        let alt = |tag, name: &str, bindings, body| FrontendAlt {
            tag,
            ctor_name: name.to_owned(),
            bindings,
            body,
        };
        let mut args: Vec<FrontendExpr> = self.types.values().cloned().collect();
        args.extend([concat([var(&r), str_lit(", ")]), var(&t)]);
        let more = app(name, args);
        let end = concat([var(&r), str_lit(")")]);
        let rest = case_expr(
            var(&t),
            vec![
                alt(TAG_NIL, "Nil", Vec::new(), end),
                alt(TAG_CONS, "_Cons", vec![h2, t2], more),
            ],
            None,
        );
        let list = case_expr(
            var(&xs),
            vec![
                alt(TAG_NIL, "Nil", Vec::new(), concat([var(&s), str_lit(")")])),
                alt(
                    TAG_CONS,
                    "_Cons",
                    vec![h, t],
                    let_in(r, concat([var(&s), head]), rest),
                ),
            ],
            None,
        );
        let body = if_else(is_null(&xs), str_lit("null"), list);
        (vec![s, xs], body)
    }

    fn data_text(
        &mut self,
        ty: &Ty,
        cases: &[DataCase],
        instances: bool,
    ) -> (Vec<String>, FrontendExpr) {
        let x = self.fresh.fresh("_x");
        let mut alts = Vec::new();
        for case in cases {
            let own = self.own_function(case, Relation::Text);
            let is_class = self.class_metas.contains_key(&case.symbol);
            alts.push(self.alternative(case, |ctx, fields| {
                if let Some((owner, f)) = own {
                    return string_text(ctx.own_call(&owner, ty, &f, vec![var(&x)]));
                }
                let is_tuple = case.symbol.starts_with("_Tuple");
                let name = if is_tuple { "" } else { &case.name };
                if fields.is_empty() {
                    return str_lit(if is_class {
                        format!("{name}()")
                    } else {
                        name.to_owned()
                    });
                }
                let mut parts = vec![str_lit(format!("{name}("))];
                for (i, (field, (_, ty))) in fields.iter().zip(&case.fields).enumerate() {
                    if i > 0 {
                        parts.push(str_lit(","));
                    }
                    parts.push(ctx.text_of(ty, var(field)));
                }
                parts.push(str_lit(")"));
                concat(parts)
            }));
        }
        let value = if instances {
            let stop = self.stop(" cannot determine the type of a value");
            string_text(vt_call_or(
                var(&x),
                vt_key_method("toString"),
                Vec::new(),
                alts,
                stop,
                &mut self.fresh,
            ))
        } else {
            case_expr(var(&x), alts, None)
        };
        let body = if_else(is_null(&x), str_lit("null"), value);
        (vec![x], body)
    }

    /// Whether `x` and `y` of the known type `ty` are equal.
    pub(super) fn equal(&mut self, ty: &Ty, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
        let (cases, instances) = match self.shape(Relation::Equality, ty) {
            Some(Shape::Any) => {
                return self.type_call(Relation::Equality, ty, vec![x, y], |ctx, _| {
                    ctx.any_equality()
                });
            }
            Some(Shape::Param(name)) => {
                let same = self.type_field(self.types[&name].clone(), 4);
                return call_closure(same, vec![x, y]);
            }
            Some(Shape::Real | Shape::Single) => return prim(PrimOp::FEq, vec![x, y]),
            Some(Shape::Text) => return string_equals(x, y),
            Some(Shape::Data { cases, instances }) => (cases, instances),
            Some(Shape::Vector(item)) => {
                let list = |e| app(format!("{VECTOR}__toList"), vec![e]);
                return self.equal(&Ty::app(con("List"), item), list(x), list(y));
            }
            Some(Shape::Range) => return app(format!("{RANGE}__sameElements"), vec![x, y]),
            Some(Shape::List(item)) => {
                let case = |tag, name: &str, fields: Vec<Ty>| DataCase {
                    name: name.to_owned(),
                    symbol: name.to_owned(),
                    tag,
                    fields: fields.into_iter().map(|t| (String::new(), t)).collect(),
                };
                let cons = vec![item, ty.clone()];
                let cases = vec![
                    case(TAG_NIL, "Nil", Vec::new()),
                    case(TAG_CONS, "_Cons", cons),
                ];
                (cases, Vec::new())
            }
            _ => return prim(PrimOp::Eq, vec![x, y]),
        };
        self.type_call(Relation::Equality, ty, vec![x, y], |ctx, _| {
            ctx.data_equality(ty, &cases, &instances)
        })
    }

    fn data_equality(
        &mut self,
        ty: &Ty,
        cases: &[DataCase],
        instances: &[String],
    ) -> (Vec<String>, FrontendExpr) {
        let [x, y] = ["_x", "_y"].map(|n| self.fresh.fresh(n));
        let mut alts = Vec::new();
        for case in cases {
            let own = self.own_function(case, Relation::Equality);
            alts.push(self.alternative(case, |ctx, xs| {
                if let Some((owner, f)) = own {
                    let other = ctx.boxed(ty, var(&y));
                    return ctx.own_call(&owner, ty, &f, vec![var(&x), other]);
                }
                let same = ctx.alternative(case, |ctx, ys| {
                    let mut all = bool_lit(true);
                    for (i, (_, ty)) in case.fields.iter().enumerate().rev() {
                        all = and(ctx.equal(ty, var(&xs[i]), var(&ys[i])), all);
                    }
                    all
                });
                case_expr(var(&y), vec![same], Some(bool_lit(false))) // default: another constructor
            }));
        }
        let value = match instances {
            [] => case_expr(var(&x), alts, None),
            _ if instances.iter().any(|class| self.has_own_equality(class)) => {
                let other = self.boxed(ty, var(&y));
                let stop = self.stop(" cannot determine the type of a value");
                vt_call_or(
                    var(&x),
                    vt_key_method("equals"),
                    vec![other],
                    alts,
                    stop,
                    &mut self.fresh,
                )
            }
            _ => {
                alts.push(FrontendAlt {
                    tag: TAG_INST,
                    ctor_name: "_Inst".to_owned(),
                    bindings: vec![self.fresh.fresh("_vt"), self.fresh.fresh("_tag")],
                    body: prim(PrimOp::Eq, vec![var(&x), var(&y)]),
                });
                case_expr(var(&x), alts, None)
            }
        };
        let body = if_else(
            is_null(&x),
            is_null(&y),
            if_else(is_null(&y), bool_lit(false), value), // default: only `y` is `null`
        );
        (vec![x, y], body)
    }

    /// Whether an instance of `class` can have its own `equals`.
    fn has_own_equality(&self, class: &str) -> bool {
        self.class_metas.values().any(|m| {
            defines(m, "equals")
                && (linearized_ancestors(&m.symbol, &self.class_metas)
                    .iter()
                    .any(|a| a == class)
                    || linearized_ancestors(class, &self.class_metas).contains(&m.symbol)
                    // A class can extend both.
                    || m.kind == ClassKind::Trait)
        })
    }

    /// The methods that every instance has: the `toString` of an exception and of a `case object`,
    /// and `equals` where the program defines one.
    pub(super) fn common_methods(
        &mut self,
        sym: &str,
        exception_text: Option<&FrontendExpr>,
    ) -> Vec<(u32, FrontendExpr)> {
        let mut methods = Vec::new();
        let none = BTreeSet::new();
        let is_case_object = self
            .env
            .inference
            .data
            .get(&object_type(sym))
            .is_some_and(|d| d.display.has_own_text);
        if let Some(text) = exception_text {
            methods.push((vt_key_method("toString"), text.clone()));
        } else if is_case_object {
            let this = self.fresh.fresh("_t");
            let text = self.lift_closure(vec![this], str_lit(symbol_name(sym)), &none);
            methods.push((vt_key_method("toString"), text));
        }
        if self.all_class_members.contains("equals") {
            let [x, y] = ["_x", "_y"].map(|n| self.fresh.fresh(n));
            let same = self.is_the_same(&x, &y);
            let same = self.lift_closure(vec![x, y], same, &none);
            methods.push((vt_key_method("equals"), same));
        }
        methods
    }
}

fn method_of(relation: Relation) -> &'static str {
    match relation {
        Relation::Equality => "equals",
        Relation::Text | Relation::Any => "toString",
    }
}

/// `ty` with the names that the program writes, for the search of extension methods and givens.
pub(super) fn source_type(ty: &Ty) -> Ty {
    match ty {
        Ty::Con(name) if matches!(name.as_str(), "Nothing" | "Null" | "Any") => Ty::Undetermined,
        Ty::Con(name) => Ty::Con(symbol_name(class_of(name))),
        Ty::App(f, a) => Ty::app(source_type(f), source_type(a)),
        Ty::Pi { dom, cod, .. } => Ty::arrow(source_type(dom), source_type(cod)),
        t => t.clone(),
    }
}
