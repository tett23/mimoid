//! The operations that are chosen by the types that the inference found (ADR 0303).

use super::boxes;
use super::integer::{conversion, is_unsigned_64};
use super::iterate::{KIND_ARRAY, KIND_SEQUENCE, KIND_STRING, KIND_UNKNOWN, sequence_function};
use super::{
    LowerCtx, TAG_CONS, TAG_ERROR, TAG_NIL, TAG_NONE, TAG_OK, TAG_SOME, TAG_TUPLE2, TAG_TUPLE3,
    TAG_TUPLE4, TAG_VALUE_NONE, TAG_VALUE_SOME, TypedExpr, promote_if_needed,
};
use crate::typeck::{
    ARRAY, BIGINT, BOOL, CHAR, EXN, FLOAT, FLOAT32, LAZY, LIST, OBJ, OPTION, REF, REF_TYPE, RESULT,
    SEQ, STRING, UNIT, VALUE_OPTION, argument_of, is_integer, tuple, tuple_items,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::exact;
use mimoid_lang_common::infer::{Place, is_determined, place_of};
use mimoid_lang_common::ir::{
    app, bool_lit, case_expr, if_else, int, let_in, prim, simple_fn, unsupported, var,
};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// The functions that compare or write the values of one type, by the type.
#[derive(Default)]
pub(super) struct TypeFunctions {
    names: BTreeMap<(Relation, String), String>,
    pub(super) funcs: Vec<FrontendFunc>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Relation {
    Equality,
    Order,
    /// `ToString`
    Plain,
    /// `%A`
    Structured,
}

/// The tag, the symbol and the types of the fields of a constructor.
pub(super) type Case = (u32, String, Vec<Ty>);

/// How the values of a type are compared.
enum Shape {
    Integer,
    Unsigned,
    /// `bigint`
    Exact,
    Float,
    Text,
    Array(Ty),
    /// A list, a set, an array, a string or a sequence that is computed when it is read
    Sequence(Ty),
    /// The constructors in order.
    Cases(Vec<Case>),
}

/// The result of an order when a `nan` makes two values unordered.
const UNORDERED: i64 = i64::MIN;

/// The number of types that one comparison may need. A type that contains itself with ever
/// larger arguments has no end.
const MAX_COMPARED_TYPES: usize = 100;

/// A function of the embedded library that only the lowering calls.
pub(super) fn library(name: &str) -> String {
    qualified_symbol(&ModulePath::from_dotted("Operators"), name)
}

/// Whether the function `name` of one argument has an operation for each type of the argument.
pub(super) fn is_chosen_by_argument(name: &str) -> bool {
    conversion(name).is_some()
        || [
            "string", "float", "double", "float32", "single", "abs", "round", "sqrt", "isNull",
        ]
        .contains(&name)
}

/// `cond && rest`
fn and(cond: FrontendExpr, rest: FrontendExpr) -> FrontendExpr {
    match rest {
        FrontendExpr::BoolLit(true) => cond,
        rest => if_else(cond, rest, bool_lit(false)),
    }
}

impl LowerCtx {
    /// `e` with the type that the inference found for the expression at `place`. Where the
    /// type is not known, `e` keeps what the lowering knows about it.
    pub(super) fn typed(&mut self, place: Place, e: TypedExpr) -> TypedExpr {
        let (ty, change_from, is_converted) = {
            let Some(table) = self.active_table() else {
                return e;
            };
            (
                table.get(place).cloned(),
                table.change(place).map(|c| c.from.clone()),
                table.is_converted(place),
            )
        };
        if let Some(from) = change_from
            .as_ref()
            .filter(|_| ty.as_ref().is_some_and(boxes::is_object))
        {
            return if e.ty.as_ref().is_some_and(boxes::is_object) {
                e
            } else {
                let known = e.ty.clone().unwrap_or_else(|| from.clone());
                self.as_object(&known, e.expr)
            };
        }
        if let (Some(to), Some(from)) = (
            ty.as_ref().filter(|t| t.head_con() == Some(SEQ)),
            change_from.as_ref(),
        ) {
            return self.as_sequence(from, to, e);
        }
        if let (Some(to), Some(from)) = (&ty, &change_from)
            && let Some(table) = self.as_interface(from, to, &e)
        {
            return table;
        }
        if is_converted {
            let expr = promote_if_needed(e.expr, e.is_float, true);
            return TypedExpr::float(expr).of_type(&Ty::con(FLOAT));
        }
        match ty.as_ref() {
            Some(ty) => e.of_type(ty),
            None => e,
        }
    }

    /// The type that the inference found for `node`, when every part of it is known.
    pub(super) fn type_at(&self, node: &CstNode) -> Option<Ty> {
        self.type_at_place(place_of(node))
    }

    pub(super) fn type_at_place(&self, place: Place) -> Option<Ty> {
        let table = self.active_table()?;
        let ty = table.get(place)?;
        is_determined(ty).then(|| ty.clone())
    }

    /// The name of the type that the inference found for `node`, whose arguments may be unknown.
    pub(super) fn type_head(&self, node: &CstNode) -> Option<String> {
        let table = self.active_table()?;
        table.get(place_of(node))?.head_con().map(str::to_owned)
    }

    /// Whether `node` is of the type `unit`, or `None` when its type is not known. A type
    /// variable is not `unit`.
    pub(super) fn is_unit(&self, node: &CstNode) -> Option<bool> {
        let table = self.active_table()?;
        match table.get(place_of(node))? {
            Ty::Undetermined | Ty::Meta(_) => None,
            ty => Some(*ty == Ty::con(UNIT)),
        }
    }

    /// The type of the operands of an operation on two values of one type.
    fn operand_type(l: &TypedExpr, r: &TypedExpr) -> Option<Ty> {
        let is_sequence = |e: &&TypedExpr| e.ty.as_ref().is_some_and(|t| t.head_con() == Some(SEQ));
        let sequence = [l, r].into_iter().find(is_sequence);
        sequence.unwrap_or(l).ty.clone().or_else(|| r.ty.clone())
    }

    /// `l op r` for a comparison operator on values that are compared by their structure or
    /// as strings, or `None` for the values that the machine compares.
    pub(super) fn compare_values(
        &mut self,
        op: &str,
        l: &TypedExpr,
        r: &TypedExpr,
    ) -> Option<FrontendExpr> {
        let ty = Self::operand_type(l, r)?;
        if !matches!(
            self.shape(&ty)?,
            Shape::Text | Shape::Array(_) | Shape::Sequence(_) | Shape::Cases(_)
        ) || !self.is_comparable(&ty)
        {
            return None;
        }
        let (x, y) = (l.expr.clone(), r.expr.clone());
        Some(match op {
            "=" => self.equal(&ty, x, y),
            "<>" | "!=" => if_else(self.equal(&ty, x, y), bool_lit(false), bool_lit(true)),
            _ => {
                let order = self.order(&ty, bool_lit(false), x, y);
                let c = self.fresh.fresh("_order");
                let test = match op {
                    "<" => PrimOp::Lt,
                    "<=" => PrimOp::Le,
                    ">" => PrimOp::Gt,
                    ">=" => PrimOp::Ge,
                    _ => return None,
                };
                let holds = if_else(
                    prim(PrimOp::Eq, vec![var(&c), int(UNORDERED)]),
                    bool_lit(false),
                    prim(test, vec![var(&c), int(0)]),
                );
                let_in(c, order, holds)
            }
        })
    }

    /// `compare l r`, `min l r` and `max l r`, or `None` when the type is not known.
    pub(super) fn choose_order(
        &mut self,
        name: &str,
        l: &TypedExpr,
        r: &TypedExpr,
    ) -> Option<TypedExpr> {
        let ty = Self::operand_type(l, r)?;
        if !self.is_comparable(&ty) || self.has_no_order(&ty) {
            return None;
        }
        let (x, y) = (self.fresh.fresh("_x"), self.fresh.fresh("_y"));
        let result = match name {
            "compare" => {
                let order = self.order(&ty, bool_lit(true), var(&x), var(&y));
                TypedExpr::scalar(order)
            }
            "min" | "max" => {
                let value = |v: &String| TypedExpr::scalar(var(v)).of_type(&ty);
                let op = if name == "min" { "<" } else { ">" };
                let chosen = self.combine_fs_compare(value(&x), op, value(&y)).expr;
                let either = if_else(chosen, var(&x), var(&y));
                // A `nan` is the smallest and the largest number.
                let expr = if matches!(self.shape(&ty), Some(Shape::Float)) {
                    if_else(prim(PrimOp::FEq, vec![var(&x), var(&x)]), either, var(&x))
                } else {
                    either
                };
                TypedExpr::scalar(expr).of_type(&ty)
            }
            _ => return None,
        };
        let expr = let_in(&x, l.expr.clone(), let_in(&y, r.expr.clone(), result.expr));
        Some(TypedExpr { expr, ..result })
    }

    /// The function `name` as a value of the type `ty`: a closure that chooses the operation
    /// by the types of the arguments. `None` when no operation is chosen here.
    pub(super) fn function_value(
        &mut self,
        name: &str,
        ty: &Ty,
    ) -> Result<Option<TypedExpr>, String> {
        let mut args = Vec::new();
        let mut rest = ty;
        while let Ty::Pi { dom, cod, .. } = rest {
            args.push((self.fresh.fresh("_a"), (**dom).clone()));
            rest = cod;
        }
        let values: Vec<TypedExpr> = args
            .iter()
            .map(|(v, t)| TypedExpr::scalar(var(v)).of_type(t))
            .collect();
        let body = match (name, values.as_slice()) {
            ("compare" | "min" | "max", [l, r]) => self.choose_order(name, l, r),
            ("&&", [l, r]) => Some(TypedExpr::scalar(and(l.expr.clone(), r.expr.clone()))),
            ("||", [l, r]) => {
                let either = if_else(l.expr.clone(), bool_lit(true), r.expr.clone());
                Some(TypedExpr::scalar(either))
            }
            ("@", [l, r]) => Some(self.inline_list_append(l.clone(), r.clone())),
            ("~-" | "~+" | "~~~", [x]) => self.operate_prefix(name, x.clone()).ok(),
            (op, [l, r]) if !op.starts_with(|c: char| c.is_alphanumeric() || c == '_') => {
                self.operate(op, l.clone(), r.clone()).ok()
            }
            (_, [_]) if is_chosen_by_argument(name) => {
                Some(self.lower_builtin_call(&[name.to_owned()], values)?)
            }
            _ => None,
        };
        let Some(TypedExpr { expr: body, .. }) = body else {
            return Ok(None);
        };
        let params = args.into_iter().map(|(v, _)| v).collect();
        let closure = self.lift_closure(params, body, &BTreeSet::new());
        Ok(Some(TypedExpr::scalar(closure).of_type(ty)))
    }

    /// `l op r` for an arithmetic operator.
    pub(super) fn arithmetic(
        &mut self,
        l: TypedExpr,
        op: &str,
        r: TypedExpr,
    ) -> Result<TypedExpr, String> {
        if op == "+" && (l.is_string || r.is_string) {
            let text = prim(PrimOp::Append, vec![l.expr, r.expr]);
            return Ok(TypedExpr::string(text));
        }
        if !l.is_float && !r.is_float {
            return self.integer_arithmetic(op, l, r);
        }
        let args = vec![
            promote_if_needed(l.expr, l.is_float, true),
            promote_if_needed(r.expr, r.is_float, true),
        ];
        Ok(TypedExpr::float(match op {
            "%" => app(library("__remainder"), args),
            "-" => prim(PrimOp::FSub, args),
            "*" => prim(PrimOp::FMul, args),
            "/" => prim(PrimOp::FDiv, args),
            _ => prim(PrimOp::FAdd, args),
        }))
    }

    /// `round x`, which rounds a half to the even neighbor.
    pub(super) fn round(&self, x: FrontendExpr) -> TypedExpr {
        TypedExpr::float(app(library("__round"), vec![x]))
    }

    /// Whether the machine does not compare the values of `ty` as integers. A type whose values
    /// F# does not compare is not such a type.
    pub(super) fn needs_comparison(&self, ty: &Ty) -> bool {
        self.shape(ty)
            .is_some_and(|shape| !matches!(shape, Shape::Integer))
    }

    fn shape(&self, ty: &Ty) -> Option<Shape> {
        if is_integer(ty) {
            return Some(if is_unsigned_64(ty) {
                Shape::Unsigned
            } else {
                Shape::Integer
            });
        }
        if let Some(items) = tuple_items(ty) {
            let (tag, name) = match items.len() {
                2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
                3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
                4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
                n => {
                    let name = format!("_Tuple{n}");
                    let tag = self.ctors.borrow_mut().get_or_register(&name, n);
                    (tag, name)
                }
            };
            let fields = items.into_iter().cloned().collect();
            return Some(Shape::Cases(vec![(tag, name, fields)]));
        }
        if let Some(item) = argument_of(ty, ARRAY) {
            return Some(Shape::Array(item.clone()));
        }
        let case = |tag: u32, name: &str, fields: &[&Ty]| {
            let fields = fields.iter().map(|&t| t.clone()).collect();
            (tag, name.to_owned(), fields)
        };
        let (head, args) = ty.spine();
        let Ty::Con(con) = head else {
            return None;
        };
        Some(match (con.as_str(), args.as_slice()) {
            (FLOAT | FLOAT32, []) => Shape::Float,
            (STRING, []) => Shape::Text,
            (BIGINT, []) => Shape::Exact,
            (BOOL | CHAR | UNIT, []) => Shape::Integer,
            // Two lazy values are equal when they are the same one.
            (LAZY, [_]) => Shape::Integer,
            (SEQ, [item]) => Shape::Sequence((*item).clone()),
            (LIST, [item]) => Shape::Cases(vec![
                case(TAG_NIL, "Nil", &[]),
                case(TAG_CONS, "_Cons", &[item, ty]),
            ]),
            // The items of a set and the pairs of a map are lists in the order of the keys.
            ("Set", [item]) => Shape::Cases(vec![
                case(TAG_NIL, "Nil", &[]),
                case(TAG_CONS, "_Cons", &[item, ty]),
            ]),
            ("Map", [key, value]) => {
                let pair = tuple(vec![(*key).clone(), (*value).clone()]);
                Shape::Cases(vec![
                    case(TAG_NIL, "Nil", &[]),
                    case(TAG_CONS, "_Cons", &[&pair, ty]),
                ])
            }
            (OPTION, [item]) => Shape::Cases(vec![
                case(TAG_NONE, "None", &[]),
                case(TAG_SOME, "Some", &[item]),
            ]),
            (VALUE_OPTION, [item]) => Shape::Cases(vec![
                case(TAG_VALUE_NONE, "ValueNone", &[]),
                case(TAG_VALUE_SOME, "ValueSome", &[item]),
            ]),
            (RESULT, [ok, error]) => Shape::Cases(vec![
                case(TAG_OK, "Ok", &[ok]),
                case(TAG_ERROR, "Error", &[error]),
            ]),
            (REF, [item]) => Shape::Cases(vec![self.reference_case(item)?]),
            _ => {
                let cases = self.env.inference.data.get(con)?.cases_for(&args)?;
                // A type without constructors is an enumeration, whose values are integers.
                if cases.is_empty() {
                    return Some(Shape::Integer);
                }
                let fields = |fs: Vec<(String, Ty)>| fs.into_iter().map(|(_, t)| t).collect();
                Shape::Cases(
                    cases
                        .into_iter()
                        .map(|c| (c.tag, c.symbol, fields(c.fields)))
                        .collect(),
                )
            }
        })
    }

    /// The tag, the symbol and the types of the items of a tuple type.
    pub(super) fn tuple_case(&self, ty: &Ty) -> Option<Case> {
        tuple_items(ty)?;
        match self.shape(ty)? {
            Shape::Cases(cases) => cases.into_iter().next(),
            _ => None,
        }
    }

    /// Whether `ty` is an enumeration, whose values are integers.
    pub(super) fn is_enumeration(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Con(c) if self.env.inference.data.contains_key(c))
            && matches!(self.shape(ty), Some(Shape::Integer))
    }

    /// Whether the values of `ty` and of the types inside it are compared here.
    fn is_comparable(&self, ty: &Ty) -> bool {
        let mut seen = BTreeSet::new();
        let mut open = vec![ty.clone()];
        while let Some(t) = open.pop() {
            if seen.contains(&t) {
                continue;
            }
            if !is_determined(&t) || seen.len() >= MAX_COMPARED_TYPES {
                return false;
            }
            match self.shape(&t) {
                None => return false,
                Some(Shape::Array(item) | Shape::Sequence(item)) => open.push(item),
                Some(Shape::Cases(cases)) => {
                    open.extend(cases.into_iter().flat_map(|(.., fields)| fields));
                }
                Some(_) => {}
            }
            seen.insert(t);
        }
        true
    }

    /// True when it is not known how .NET compares the values of `ty`: they hold an exception, an
    /// `obj` or a sequence of unknown items. .NET compares the exceptions of `exception E of ...`
    /// by their fields and the others by their identity.
    pub(super) fn has_two_equalities(&self, ty: &Ty) -> bool {
        self.holds(ty, &[EXN, OBJ]) || self.holds(ty, &[SEQ]) && !self.is_comparable(ty)
    }

    /// True when `ty` holds a type whose values have no order here.
    pub(super) fn has_no_order(&self, ty: &Ty) -> bool {
        self.holds(ty, &[EXN, OBJ, SEQ])
    }

    /// Whether a value of `ty` may have a part of one of the types `names`.
    fn holds(&self, ty: &Ty, names: &[&str]) -> bool {
        let mut seen = BTreeSet::new();
        let mut open = vec![ty.clone()];
        while let Some(t) = open.pop() {
            if t.head_con().is_some_and(|c| names.contains(&c)) {
                return true;
            }
            if seen.contains(&t) || seen.len() >= MAX_COMPARED_TYPES {
                continue;
            }
            open.extend(t.spine().1.into_iter().cloned());
            if let Some(Shape::Cases(cases)) = self.shape(&t) {
                open.extend(cases.into_iter().flat_map(|(.., fields)| fields));
            }
            seen.insert(t);
        }
        false
    }

    /// The function that compares or writes the values of `ty`, made on its first use.
    pub(super) fn type_function(
        &mut self,
        relation: Relation,
        ty: &Ty,
        make: impl FnOnce(&mut Self, &str) -> FrontendFunc,
    ) -> String {
        let key = (relation, ty.encode());
        if let Some(name) = self.type_functions.borrow().names.get(&key) {
            return name.clone();
        }
        let count = self.type_functions.borrow().names.len();
        let name = self.gen_sym(&format!(
            "{}_{count}",
            match relation {
                Relation::Equality => "equal",
                Relation::Order => "order",
                Relation::Plain => "plain",
                Relation::Structured => "structured",
            }
        ));
        self.type_functions
            .borrow_mut()
            .names
            .insert(key, name.clone());
        let func = make(self, &name);
        self.type_functions.borrow_mut().funcs.push(func);
        name
    }

    /// Whether `x` and `y` of the type `ty` are equal.
    pub(super) fn equal(&mut self, ty: &Ty, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
        let shape = self.shape(ty);
        if matches!(shape, Some(Shape::Exact)) {
            return exact::ex(PrimOp::Eq, x, y);
        }
        let args = vec![x, y];
        match shape {
            Some(Shape::Float) => prim(PrimOp::FEq, args),
            Some(Shape::Text) => prim(PrimOp::StrEq, args),
            Some(Shape::Array(item)) => {
                let same_length = prim(
                    PrimOp::Eq,
                    args.iter()
                        .map(|a| prim(PrimOp::ArrayLen, vec![a.clone()]))
                        .collect(),
                );
                let f = self.type_function(Relation::Equality, ty, |ctx, name| {
                    ctx.array_equality(name, &item)
                });
                and(same_length, app(f, [args, vec![int(0)]].concat()))
            }
            Some(Shape::Sequence(item)) => {
                let f = self.type_function(Relation::Equality, ty, |ctx, name| {
                    ctx.sequence_equality(name, &item)
                });
                app(f, args)
            }
            Some(Shape::Cases(cases)) => {
                let f = self.type_function(Relation::Equality, ty, |ctx, name| {
                    ctx.case_equality(name, &cases)
                });
                app(f, args)
            }
            _ => prim(PrimOp::Eq, args),
        }
    }

    /// The function that compares two values of the type `seq<item>`: lists, sets, arrays and
    /// strings by their items, and other sequences by their identity. A list, a set and an array
    /// are never equal.
    fn sequence_equality(&mut self, name: &str, item: &Ty) -> FrontendFunc {
        let [x, y, a, b] = ["_x", "_y", "_a", "_b"].map(|n| self.fresh.fresh(n));
        let of = |con: &str| Ty::app(Ty::con(con), item.clone());
        let is = |k: &String, kind| prim(PrimOp::Eq, vec![var(k), int(kind)]);
        let items = |v: &String| sequence_function("toList", vec![var(v)]);
        // The values of `Seq.empty` have a kind of their own and no items, so they are equal.
        let lists = self.equal(&of(LIST), items(&x), items(&y));
        let arrays = self.equal(&of(ARRAY), var(&x), var(&y));
        let strings = if *item == Ty::con(CHAR) {
            prim(PrimOp::StrEq, vec![var(&x), var(&y)])
        } else {
            bool_lit(false)
        };
        let same = if_else(is(&a, KIND_STRING), strings, lists);
        let same = if_else(is(&a, KIND_ARRAY), arrays, same);
        let identical = prim(PrimOp::Eq, vec![var(&x), var(&y)]);
        let same = if_else(is(&a, KIND_SEQUENCE), identical, same);
        let one_kind = prim(PrimOp::Eq, vec![var(&a), var(&b)]);
        let mut body = if_else(one_kind, same, bool_lit(false));
        for kind in [0, KIND_UNKNOWN] {
            let why = "cannot compare a value of the type `seq` that may be a set or a map";
            let why = unsupported(&mut self.fresh, why);
            let is_one = if_else(is(&a, kind), bool_lit(true), is(&b, kind));
            body = if_else(is_one, why, body);
        }
        let body = let_in(&b, self.sequence_kind(var(&y)), body);
        let body = let_in(&a, self.sequence_kind(var(&x)), body);
        simple_fn(name, false, vec![x, y], body)
    }

    /// The function of two arrays of one length and an index that compares them from there.
    fn array_equality(&mut self, name: &str, item: &Ty) -> FrontendFunc {
        let [x, y, i] = ["_x", "_y", "_i"].map(|n| self.fresh.fresh(n));
        let get = |a: &String| prim(PrimOp::ArrayGet, vec![var(a), var(&i)]);
        let next = prim(PrimOp::Add, vec![var(&i), int(1)]);
        let rest = app(name, vec![var(&x), var(&y), next]);
        let same = self.equal(item, get(&x), get(&y));
        let end = prim(
            PrimOp::Eq,
            vec![var(&i), prim(PrimOp::ArrayLen, vec![var(&x)])],
        );
        let body = if_else(end, bool_lit(true), and(same, rest));
        simple_fn(name, false, vec![x, y, i], body)
    }

    fn alternative(
        &mut self,
        (tag, symbol, fields): &Case,
        body: impl FnOnce(&mut Self, &[String]) -> FrontendExpr,
    ) -> FrontendAlt {
        self.ctors
            .borrow_mut()
            .register_fixed(symbol.clone(), *tag, fields.len());
        let bindings: Vec<String> = fields.iter().map(|_| self.fresh.fresh("_f")).collect();
        let body = body(self, &bindings);
        let (bindings, body) = self.read_cells(symbol, bindings, body);
        FrontendAlt {
            tag: *tag,
            ctor_name: symbol.clone(),
            bindings,
            body,
        }
    }

    fn case_equality(&mut self, name: &str, cases: &[Case]) -> FrontendFunc {
        let [x, y] = ["_x", "_y"].map(|n| self.fresh.fresh(n));
        let alts = cases
            .iter()
            .map(|case| {
                self.alternative(case, |ctx, xs| {
                    let same = ctx.alternative(case, |ctx, ys| {
                        let fields: Vec<FrontendExpr> = case
                            .2
                            .iter()
                            .zip(xs.iter().zip(ys))
                            .map(|(t, (a, b))| ctx.equal(t, var(a), var(b)))
                            .collect();
                        fields
                            .into_iter()
                            .rev()
                            .fold(bool_lit(true), |rest, field| and(field, rest))
                    });
                    let other = (cases.len() > 1).then(|| bool_lit(false));
                    case_expr(var(&y), vec![same], other)
                })
            })
            .collect();
        let body = case_expr(var(&x), alts, None);
        simple_fn(name, false, vec![x, y], body)
    }

    /// The order of `x` and `y` of the type `ty`: negative, zero, positive, or
    /// [`UNORDERED`]. When `total` holds, a `nan` has a place in the order, as in `compare`.
    fn order(
        &mut self,
        ty: &Ty,
        total: FrontendExpr,
        x: FrontendExpr,
        y: FrontendExpr,
    ) -> FrontendExpr {
        match self.shape(ty) {
            Some(Shape::Float) => {
                // `total` is a parameter or a literal, so it can be used as it is.
                app(library("__compareFloats"), vec![total, x, y])
            }
            Some(Shape::Text) => app(library("__compareStrings"), vec![x, y]),
            Some(Shape::Array(item)) => {
                let f = self.type_function(Relation::Order, ty, |ctx, name| {
                    ctx.array_order(name, &item)
                });
                app(f, vec![total, x, y, int(0)])
            }
            Some(Shape::Cases(cases)) => {
                let f = self.type_function(Relation::Order, ty, |ctx, name| {
                    ctx.case_order(name, &cases)
                });
                app(f, vec![total, x, y])
            }
            shape => {
                let is_exact = matches!(shape, Some(Shape::Exact));
                let less = if matches!(shape, Some(Shape::Unsigned)) {
                    PrimOp::ULt
                } else {
                    PrimOp::Lt
                };
                let [a, b] = ["_x", "_y"].map(|n| self.fresh.fresh(n));
                let test = |op, l: &String, r: &String| {
                    if is_exact {
                        exact::ex(op, var(l), var(r))
                    } else {
                        prim(op, vec![var(l), var(r)])
                    }
                };
                let body = if_else(
                    test(less, &a, &b),
                    int(-1),
                    if_else(test(PrimOp::Eq, &a, &b), int(0), int(1)),
                );
                let_in(a, x, let_in(b, y, body))
            }
        }
    }

    /// `first`, or `rest` when `first` is zero.
    fn then_order(&mut self, first: FrontendExpr, rest: FrontendExpr) -> FrontendExpr {
        let c = self.fresh.fresh("_order");
        let equal = prim(PrimOp::Eq, vec![var(&c), int(0)]);
        let_in(&c, first, if_else(equal, rest, var(&c)))
    }

    /// The function of two arrays and an index: a shorter array is smaller, and arrays of
    /// one length are ordered by their items.
    fn array_order(&mut self, name: &str, item: &Ty) -> FrontendFunc {
        let [total, x, y, i] = ["_total", "_x", "_y", "_i"].map(|n| self.fresh.fresh(n));
        let len = |a: &String| prim(PrimOp::ArrayLen, vec![var(a)]);
        let get = |a: &String| prim(PrimOp::ArrayGet, vec![var(a), var(&i)]);
        let next = prim(PrimOp::Add, vec![var(&i), int(1)]);
        let rest = app(name, vec![var(&total), var(&x), var(&y), next]);
        let first = self.order(item, var(&total), get(&x), get(&y));
        let items = self.then_order(first, rest);
        let body = if_else(
            prim(PrimOp::Lt, vec![len(&x), len(&y)]),
            int(-1),
            if_else(
                prim(PrimOp::Gt, vec![len(&x), len(&y)]),
                int(1),
                if_else(prim(PrimOp::Eq, vec![var(&i), len(&x)]), int(0), items),
            ),
        );
        simple_fn(name, false, vec![total, x, y, i], body)
    }

    fn case_order(&mut self, name: &str, cases: &[Case]) -> FrontendFunc {
        let [total, x, y] = ["_total", "_x", "_y"].map(|n| self.fresh.fresh(n));
        let alts = cases
            .iter()
            .enumerate()
            .map(|(i, case)| {
                self.alternative(case, |ctx, xs| {
                    let alts = cases
                        .iter()
                        .enumerate()
                        .map(|(j, other)| {
                            ctx.alternative(other, |ctx, ys| {
                                if i != j {
                                    return int(i as i64 - j as i64);
                                }
                                let fields: Vec<FrontendExpr> = case
                                    .2
                                    .iter()
                                    .zip(xs.iter().zip(ys))
                                    .map(|(t, (a, b))| ctx.order(t, var(&total), var(a), var(b)))
                                    .collect();
                                let mut fields = fields.into_iter().rev();
                                let last = fields.next().unwrap_or_else(|| int(0));
                                fields.fold(last, |rest, field| ctx.then_order(field, rest))
                            })
                        })
                        .collect();
                    case_expr(var(&y), alts, None)
                })
            })
            .collect();
        let body = case_expr(var(&x), alts, None);
        simple_fn(name, false, vec![total, x, y], body)
    }
}

impl TypedExpr {
    /// `self` with what the type `ty` says about it, if the type is known.
    pub(super) fn of_type(self, ty: &Ty) -> Self {
        let head = ty.spine().0;
        if matches!(head, Ty::Meta(_) | Ty::Var(_) | Ty::Undetermined) {
            return self;
        }
        let type_name = match head {
            Ty::Con(c) if c.contains(['.', '`']) => Some(c.clone()),
            Ty::Con(c) if c == REF => Some(REF_TYPE.to_owned()),
            _ => self.type_name,
        };
        Self {
            expr: self.expr,
            is_float: [FLOAT, FLOAT32].iter().any(|t| *ty == Ty::con(t)),
            is_array: argument_of(ty, ARRAY).is_some(),
            is_string: *ty == Ty::con(STRING),
            type_name,
            ty: is_determined(ty).then(|| ty.clone()),
        }
    }
}
