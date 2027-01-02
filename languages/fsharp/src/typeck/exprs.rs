//! The types of expressions (ADR 0303).

use super::patterns::split_path;
use super::syntax::{
    constant, conversions, core_of, is_lambda, is_plain, is_value, string_literal, wrapped, yields,
};
use super::{
    ARRAY, BIGINT, BOOL, CHAR, CULTURE_INFO, DICTIONARY, ENUMERATOR, EXN, Expected, FLOAT, FLOAT32,
    HASH_SET, IDICTIONARY, INT, Infer, Kind, LAZY, LIST, NUMBER_STYLES, OBJ, OPTION, ParamSpec,
    REF, REF_TYPE, REGEX, REGEX_MATCH, REGEX_OPTIONS, RESIZE_ARRAY, SEQ, STRING, STRING_BUILDER,
    STRING_COMPARISON, STRING_SPLIT_OPTIONS, Scheme, TEXT_READER, UNICODE_CATEGORY, UNIT,
    VALUE_OPTION, argument_of, changes_to_sequence, char_change_case, char_predicate,
    dictionary_args, double_predicate, is_char_get_unicode_category, is_dictionary, is_hash_set,
    is_integer, is_invariant_culture, is_lazy_create, is_object_reference_equals, is_resize_array,
    is_string_builder, is_string_concat, is_string_equals, is_string_format,
    is_string_is_null_or_empty, is_string_join, is_string_reader, is_system_string_ctor,
    is_unchecked_defaultof, numeric_bound_value, of, try_parse_target, tuple, tuple_items,
    two_arguments_of,
};
use crate::lower::{
    atomic_base_ident, atomic_simple_path, class_path, dot_target_name, exception_type,
    has_only_elements, is_array_form, is_fn_binding, is_list_form, is_rec_lambda_binding,
    is_unit_form, paren_arg_nodes, parse_named_arg, prefix_name,
};
use mimoid_lang_common::infer::{Change, place_of};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Ty, unify};
use std::collections::{BTreeMap, BTreeSet};

/// Where the items of a comprehension go.
#[derive(Clone)]
enum Sink {
    /// The items of a list, array or sequence; `implicit` when it has no `yield`.
    Items { item: Ty, implicit: bool },
    /// The members of a builder of the type.
    Builder(Ty),
}

/// The type of the builder `seq`
const SEQ_BUILDER: &str = "Builders.SeqBuilder";

const FORMATS: [&str; 7] = [
    "printfn",
    "printf",
    "eprintfn",
    "eprintf",
    "sprintf",
    "failwithf",
    "invalidOpf",
];

impl Infer<'_> {
    /// The type of the expression `node`, recorded at its place.
    pub(super) fn expr(&mut self, node: &CstNode, expected: Expected) -> Ty {
        let core = core_of(node);
        let ty = self.core(core, expected);
        let ty = match expected {
            Expected::Want(w) => self.convert(core, w, &ty),
            _ => ty,
        };
        self.record(node, &ty);
        ty
    }

    /// Record the type of `node` and of the expressions that it wraps.
    fn record(&mut self, node: &CstNode, ty: &Ty) {
        for n in std::iter::successors(Some(node), |c| wrapped(c)) {
            self.table.record(place_of(n), ty.clone());
        }
    }

    pub(super) fn want(&mut self, node: &CstNode, ty: &Ty) {
        self.expr(node, Expected::Want(ty));
    }

    /// The type of an expression whose value is that of an enclosing expression: the type
    /// that the context needs, if it needs one.
    fn tail(&mut self, node: &CstNode, expected: Expected) -> Ty {
        let ty = self.expr(node, expected);
        match expected {
            Expected::Want(w) => w.clone(),
            _ => ty,
        }
    }

    fn core(&mut self, n: &CstNode, expected: Expected) -> Ty {
        match n.kind.as_str() {
            "BlockAt" | "ValueAt" => self.items(&n.child_rules("SeqItem"), expected),
            "SeqItem" => self.items(&[n], expected),
            "TypedExpr" => match (
                n.child_rule("AssignExpr"),
                n.child_rule("TypeWithConstraints"),
            ) {
                (Some(e), Some(a)) => {
                    let ty = self.annotation(a);
                    self.want(e, &ty);
                    ty
                }
                _ => Ty::Undetermined,
            },
            "AssignExpr" => self.assignment(n),
            "TupleExpr" => self.tuple(n, expected),
            "RangeExpr" => {
                let int = self.number(INT);
                for b in n.child_rules("OrExpr") {
                    self.want(b, &int);
                }
                of(SEQ, int)
            }
            "OrExpr" | "AndExpr" => {
                let bool = Ty::con(BOOL);
                for kind in ["AndExpr", "CompareExpr"] {
                    for e in n.child_rules(kind) {
                        self.want(e, &bool);
                    }
                }
                bool
            }
            "CompareExpr" => self.comparisons(n, expected),
            "HatExpr" => self.hat(n, expected),
            "ConsExpr" => {
                let (Some(head), Some(tail)) =
                    (n.child_rule("TypeTestExpr"), n.child_rule("ConsExpr"))
                else {
                    return Ty::Undetermined;
                };
                let item = self.s.fresh();
                let list = of(LIST, item.clone());
                if let Expected::Hint(e) | Expected::Want(e) = expected {
                    self.hint(&list, e);
                }
                self.first_want(head, &item);
                self.want(tail, &list);
                list
            }
            "TypeTestExpr" => {
                if let Some(e) = n.child_rule("AddExpr") {
                    self.expr(e, Expected::Nothing);
                }
                // The lowering compares the type of the value with the recorded types.
                for target in n.child_rules("AppType") {
                    self.tested_type(target);
                }
                Ty::con(BOOL)
            }
            "AddExpr" => self.arithmetic(n, "MulExpr", "AddOp"),
            "MulExpr" => self.arithmetic(n, "PowExpr", "MulOp"),
            "PowExpr" => self.power(n),
            "PrefixExpr" => {
                let (Some(op), Some(e)) = (n.child_rule("PrefixOp"), n.child_rule("PrefixExpr"))
                else {
                    return Ty::Undetermined;
                };
                self.prefix(n, op.collect_text().trim(), e)
            }
            "ArgExpr" => {
                let (Some(op), Some(e)) =
                    (n.child_rule("AdjacentPrefixOp"), n.child_rule("Atomic"))
                else {
                    return Ty::Undetermined;
                };
                self.prefix(n, op.collect_text().trim(), e)
            }
            "KeywordExpr" => self.keyword(n, expected),
            "AppExpr" => self.application(n, expected),
            "AppHead" => self.app_head(n, expected),
            "Atomic" => self.atomic(n, expected),
            "AtomCore" => self.atom(n, expected),
            _ => self.undetermined(n, format!("the form `{}`", n.kind)),
        }
    }

    /// Check an expression against a type that may still be unsolved: then the type of the
    /// expression solves it.
    fn first_want(&mut self, node: &CstNode, ty: &Ty) {
        if self.is_unsolved(ty) {
            let t = self.expr(node, Expected::Nothing);
            self.same(node, ty, &t);
        } else {
            self.want(node, ty);
        }
    }

    fn items(&mut self, items: &[&CstNode], expected: Expected) -> Ty {
        let mark = self.locals.len();
        let mut result = Ty::con(UNIT);
        for (i, item) in items.iter().enumerate() {
            let last = i + 1 == items.len();
            result = Ty::con(UNIT);
            if let Some(la) = item.child_rule("LetAt") {
                self.let_at(la);
                if let Some(body) = item.child_rule("BlockAt") {
                    result = self.expr(body, expected);
                    break;
                }
            } else if let Some(e) = item.child_rule("TypedExpr") {
                let plain = is_plain(item);
                let t = self.expr(
                    e,
                    if last && plain {
                        expected
                    } else {
                        Expected::Nothing
                    },
                );
                result = if plain { t } else { Ty::Undetermined };
            } else if let Some(b) = item.child_rule("BlockAt") {
                self.expr(b, Expected::Nothing);
            }
        }
        self.locals.truncate(mark);
        result
    }

    fn assignment(&mut self, n: &CstNode) -> Ty {
        let (Some(target), Some(value)) = (n.child_rule("TupleExpr"), n.child_rule("AssignExpr"))
        else {
            return Ty::Undetermined;
        };
        let t = self.expr(target, Expected::Nothing);
        if n.has_token(":=") {
            let item = self.s.fresh();
            self.same(n, &t, &of(REF, item.clone()));
            self.first_want(value, &item);
        } else {
            self.first_want(value, &t);
        }
        Ty::con(UNIT)
    }

    fn tuple(&mut self, n: &CstNode, expected: Expected) -> Ty {
        let items = n.child_rules("RangeExpr");
        let wanted: Option<Vec<Ty>> = match expected {
            Expected::Hint(e) | Expected::Want(e) => tuple_items(&self.s.shallow(e))
                .filter(|ts| ts.len() == items.len())
                .map(|ts| ts.into_iter().cloned().collect()),
            Expected::Nothing => None,
        };
        let types = items
            .iter()
            .enumerate()
            .map(|(i, e)| match (&wanted, expected) {
                (Some(ts), Expected::Want(_)) => self.tail(e, Expected::Want(&ts[i])),
                (Some(ts), _) => self.expr(e, Expected::Hint(&ts[i])),
                (None, _) => self.expr(e, Expected::Nothing),
            })
            .collect();
        tuple(types)
    }

    // Operators -----------------------------------------------------------------------

    /// The type of the operator `name` when the inputs define it as a function that is in scope.
    fn operator_definition(&mut self, name: &str) -> Option<Ty> {
        if let Some(scheme) = self.local(name).cloned() {
            return Some(scheme.instantiate(&mut self.s));
        }
        if !self.names.defines_operator(name) {
            return None;
        }
        self.path_type(&[name.to_owned()])
    }

    /// The type of `l op r` for the type `l` when the inputs define `op` as a function.
    fn defined_infix(
        &mut self,
        n: &CstNode,
        op: &str,
        l: &Ty,
        r: &CstNode,
        expected: Expected,
    ) -> Option<Ty> {
        let f = self.operator_definition(&format!("({op})"))?;
        let f = self.apply_type(n, &f, std::slice::from_ref(l));
        Some(self.apply(n, &f, &[r], expected))
    }

    /// The type of the static member `name` that the type of an operand declares, applied to
    /// the operands `args`.
    fn member_operator(&mut self, n: &CstNode, name: &str, args: &[Ty]) -> Option<Ty> {
        let f = args.iter().find_map(|t| {
            let t = self.s.shallow(t);
            self.member_type(&t, name)
        })?;
        let operands = match args {
            [one] => one.clone(),
            _ => tuple(args.to_vec()),
        };
        let result = self.s.fresh();
        Some(if self.same(n, &f, &Ty::arrow(operands, result.clone())) {
            result
        } else {
            Ty::Undetermined
        })
    }

    /// The type of the operands of an operator on the bits of integers.
    fn bits(
        &mut self,
        n: &CstNode,
        op: &str,
        l: (&Ty, Option<&CstNode>),
        r: (&Ty, Option<&CstNode>),
    ) -> Ty {
        let t = self.operands(n, l, r);
        self.integer(n, op, &t);
        t
    }

    /// Choose the operator `op` on integers by the type `t`.
    fn integer(&mut self, n: &CstNode, op: &str, t: &Ty) {
        if self.is_unsolved(t) {
            self.restricted.push((t.clone(), INT));
        }
        self.choose_by(n, op, t);
    }

    /// The common type of the operands of an operator that takes two values of one type.
    /// An operand of an undetermined type has the type of the other one.
    fn operands(
        &mut self,
        n: &CstNode,
        l: (&Ty, Option<&CstNode>),
        r: (&Ty, Option<&CstNode>),
    ) -> Ty {
        let (a, b) = (self.s.shallow(l.0), self.s.shallow(r.0));
        let one_type = |t: &Ty| {
            is_integer(t)
                || matches!(t, Ty::Con(c) if [FLOAT, FLOAT32, STRING, BOOL, CHAR, BIGINT].contains(&c.as_str()))
        };
        match (&a, &b) {
            (Ty::Undetermined, t) if one_type(t) => {
                l.1.into_iter().for_each(|n| self.record(n, t));
                b
            }
            (t, Ty::Undetermined) if one_type(t) => {
                r.1.into_iter().for_each(|n| self.record(n, t));
                a
            }
            (Ty::Undetermined, _) | (_, Ty::Undetermined) => Ty::Undetermined,
            // The lowering converts the other operand.
            (x, y) if *x == Ty::con(FLOAT) && is_integer(y) => a,
            (x, y) if is_integer(x) && *y == Ty::con(FLOAT) => b,
            (x, y) if is_integer(x) && is_integer(y) => a,
            _ => {
                if self.same(n, &a, &b) {
                    a
                } else {
                    Ty::Undetermined
                }
            }
        }
    }

    /// The type of `l op r`, and the restriction to numbers when neither type is known.
    fn arithmetic_result(
        &mut self,
        n: &CstNode,
        op: &str,
        l: (&Ty, Option<&CstNode>),
        r: (&Ty, Option<&CstNode>),
    ) -> Ty {
        for t in [l.0, r.0] {
            let t = self.s.shallow(t);
            if let Some(c) = t.head_con().map(str::to_owned)
                && self.type_def(&c).is_some()
            {
                // An operator that the type defines
                let f = self.member_type(&t, &format!("({op})"));
                let result = self.s.fresh();
                let args = tuple(vec![l.0.clone(), r.0.clone()]);
                return match f {
                    Some(f) if self.same(n, &f, &Ty::arrow(args, result.clone())) => result,
                    _ => self.undetermined(n, format!("the operator `{op}` of `{c}`")),
                };
            }
        }
        let t = self.operands(n, l, r);
        if self.is_unsolved(&t) {
            self.restricted.push((t.clone(), INT));
        }
        t
    }

    fn arithmetic(&mut self, n: &CstNode, operand: &str, operator: &str) -> Ty {
        let operands = n.child_rules(operand);
        let Some((first, rest)) = operands.split_first() else {
            return Ty::Undetermined;
        };
        let mut ty = self.expr(first, Expected::Nothing);
        let mut left = Some(*first);
        let start = place_of(first).0;
        for (op, right) in n.child_rules(operator).into_iter().zip(rest) {
            let text = op.collect_text();
            let op = text.trim();
            ty = if let Some(t) = self.defined_infix(n, op, &ty, right, Expected::Nothing) {
                t
            } else {
                let r = self.expr(right, Expected::Nothing);
                if matches!(op, "+" | "-" | "*" | "/" | "%") {
                    let t = self.arithmetic_result(n, op, (&ty, left), (&r, Some(right)));
                    self.choose_by(n, op, &t);
                    t
                } else {
                    self.member_operator(n, &format!("({op})"), &[ty, r])
                        .unwrap_or_else(|| self.unknown_operator(n, op))
                }
            };
            self.table.record((start, place_of(right).1), ty.clone());
            left = None;
        }
        ty
    }

    fn unknown_operator(&mut self, n: &CstNode, op: &str) -> Ty {
        self.undetermined(n, format!("the operator `{op}`"))
    }

    fn power(&mut self, n: &CstNode) -> Ty {
        let (Some(base), Some(op), Some(exponent)) = (
            n.child_rule("PrefixExpr"),
            n.child_rule("PowOp"),
            n.child_rule("PowExpr"),
        ) else {
            return Ty::Undetermined;
        };
        let text = op.collect_text();
        let op = text.trim();
        let l = self.expr(base, Expected::Nothing);
        if let Some(t) = self.defined_infix(n, op, &l, exponent, Expected::Nothing) {
            return t;
        }
        let r = self.expr(exponent, Expected::Nothing);
        if let Some(t) = self.member_operator(n, &format!("({op})"), &[l.clone(), r.clone()]) {
            return t;
        }
        if op != "**" {
            return self.unknown_operator(n, op);
        }
        if self.s.shallow(&l) == Ty::con(BIGINT) {
            self.same(n, &r, &Ty::con(INT));
            return l;
        }
        let t = self.operands(n, (&l, Some(base)), (&r, Some(exponent)));
        if self.is_unsolved(&t) {
            self.restricted.push((t.clone(), FLOAT));
        }
        self.choose_by(n, op, &t);
        t
    }

    fn prefix(&mut self, n: &CstNode, op: &str, operand: &CstNode) -> Ty {
        let name = prefix_name(op);
        if let Some(f) = self.operator_definition(&name) {
            return self.apply(n, &f, &[operand], Expected::Nothing);
        }
        let t = self.expr(operand, Expected::Nothing);
        if let Some(t) = self.member_operator(n, &name, std::slice::from_ref(&t)) {
            return t;
        }
        match name.as_str() {
            "(~-)" | "(~+)" => {
                if self.is_unsolved(&t) {
                    self.restricted.push((t.clone(), INT));
                }
                if name == "(~-)" {
                    self.choose_by(n, "-", &t);
                }
                t
            }
            "(~~~)" => {
                self.integer(n, op, &t);
                t
            }
            _ => self.unknown_operator(n, op),
        }
    }

    fn comparisons(&mut self, n: &CstNode, expected: Expected) -> Ty {
        let operands = n.child_rules("HatExpr");
        let operators = n.child_rules("CompareOp");
        let casts = n.child_rules("AppType");
        if !casts.is_empty() {
            for e in operands {
                self.expr(e, Expected::Nothing);
            }
            // The lowering compares the type of the value with the types of the casts.
            let mut result = Ty::Undetermined;
            for target in casts {
                result = self.annotation(target);
                self.table.record(place_of(target), result.clone());
            }
            return if operators.is_empty() {
                result
            } else {
                self.undetermined(n, "a cast inside operators".to_owned())
            };
        }
        let Some((first, rest)) = operands.split_first() else {
            return Ty::Undetermined;
        };
        let operators: Vec<String> = operators.iter().map(|o| o.collect_text()).collect();
        if rest.is_empty() {
            return self.expr(first, expected);
        }
        // The first function of `f >> g` takes what the result takes.
        let composed = operators.iter().all(|op| op.trim() == ">>");
        let probable = match expected {
            Expected::Hint(Ty::Pi { dom, .. }) | Expected::Want(Ty::Pi { dom, .. }) if composed => {
                Some(Ty::arrow((**dom).clone(), self.s.fresh()))
            }
            _ => None,
        };
        let mut ty = self.expr(
            first,
            probable.as_ref().map_or(Expected::Nothing, Expected::Hint),
        );
        let start = place_of(first).0;
        let mut end = place_of(first).1;
        let mut left = Some(*first);
        for (i, (op, right)) in operators.iter().zip(rest).enumerate() {
            let expected = if i + 1 == rest.len() {
                expected
            } else {
                Expected::Nothing
            };
            ty = if op.trim() == "|>" && self.operator_definition("(|>)").is_none() {
                self.pipe(n, (start, end), &ty, right, expected)
            } else {
                self.infix(n, (ty, left), op.trim(), right, expected)
            };
            end = place_of(right).1;
            self.table.record((start, end), ty.clone());
            left = None;
        }
        ty
    }

    /// The type of `l op r`, for the type `l.0` of the left operand. `l.1` is that operand when
    /// it has no operator of this precedence.
    fn infix(
        &mut self,
        n: &CstNode,
        l: (Ty, Option<&CstNode>),
        op: &str,
        r: &CstNode,
        expected: Expected,
    ) -> Ty {
        let (a, left) = l;
        if let Some(t) = self.defined_infix(n, op, &a, r, expected) {
            return t;
        }
        match op {
            "<<<" | ">>>" => {
                self.want(r, &Ty::con(INT));
                self.integer(n, op, &a);
                a
            }
            "<|" => match self.s.shallow(&a) {
                Ty::Pi { dom, cod, .. } => {
                    self.hint_result(&cod, expected);
                    self.expr(r, Expected::Want(&dom));
                    *cod
                }
                f => {
                    let arg = self.expr(r, Expected::Nothing);
                    self.apply_type(n, &f, &[arg])
                }
            },
            ">>" => {
                let arg = self.parameter(&a);
                let middle = self.apply_type(n, &a, std::slice::from_ref(&arg));
                let probable = Ty::arrow(middle.clone(), self.s.fresh());
                let g = self.expr(r, Expected::Hint(&probable));
                let result = self.apply_type(n, &g, &[middle]);
                Ty::arrow(arg, result)
            }
            "<<" => {
                let middle = self.parameter(&a);
                let probable = Ty::arrow(self.s.fresh(), middle);
                let f = self.expr(r, Expected::Hint(&probable));
                let arg = self.parameter(&f);
                let middle = self.apply_type(n, &f, std::slice::from_ref(&arg));
                let result = self.apply_type(n, &a, &[middle]);
                Ty::arrow(arg, result)
            }
            _ => {
                let b = self.expr(r, Expected::Hint(&a));
                match op {
                    "=" | "<>" | "!=" | "<" | "<=" | ">" | ">=" => {
                        let t = self.operands(n, (&a, left), (&b, Some(r)));
                        self.choose_by(n, op, &t);
                        Ty::con(BOOL)
                    }
                    "|||" | "&&&" => self.bits(n, op, (&a, left), (&b, Some(r))),
                    _ => self
                        .member_operator(n, &format!("({op})"), &[a, b])
                        .unwrap_or_else(|| self.unknown_operator(n, op)),
                }
            }
        }
    }

    /// The type of `x |> f` for the value `x` of the type `a` at `place`, which becomes an `obj`
    /// where `f` takes one.
    fn pipe(
        &mut self,
        n: &CstNode,
        place: (usize, usize),
        a: &Ty,
        f: &CstNode,
        expected: Expected,
    ) -> Ty {
        let result = self.s.fresh();
        self.hint_result(&result, expected);
        let probable = Ty::arrow(a.clone(), result);
        let f = self.expr(f, Expected::Hint(&probable));
        let object = Ty::con(OBJ);
        let (param, from) = (self.parameter(&f), self.s.shallow(a));
        let param = self.s.shallow(&param);
        let is_object = param == object && from != object && !matches!(from, Ty::Meta(_));
        if is_object
            || changes_to_sequence(&from, &param)
            || self.changes_to_interface(&from, &param)
        {
            let start = &n.span.start;
            let change = Change {
                line: start.line,
                column: start.column,
                from,
                to: param.clone(),
            };
            self.table.record_change_at(place, change);
            self.table.record(place, param);
        }
        self.apply_type(n, &f, std::slice::from_ref(a))
    }

    /// The type of the parameter of a function of the type `f`.
    fn parameter(&mut self, f: &Ty) -> Ty {
        match self.s.shallow(f) {
            Ty::Pi { dom, .. } => *dom,
            _ => self.s.fresh(),
        }
    }

    fn hint_result(&mut self, result: &Ty, expected: Expected) {
        if let Expected::Hint(e) | Expected::Want(e) = expected {
            self.hint(result, e);
        }
    }

    /// `@`, `^` and the operators that start with them.
    fn hat(&mut self, n: &CstNode, expected: Expected) -> Ty {
        let (Some(l), Some(op), Some(r)) = (
            n.child_rule("ConsExpr"),
            n.child_rule("HatOp"),
            n.child_rule("HatExpr"),
        ) else {
            return Ty::Undetermined;
        };
        let text = op.collect_text();
        let op = text.trim();
        if op == "@" && self.operator_definition("(@)").is_none() {
            let list = of(LIST, self.s.fresh());
            self.hint_result(&list, expected);
            self.want(l, &list);
            self.want(r, &list);
            return list;
        }
        let a = self.expr(l, Expected::Nothing);
        if let Some(t) = self.defined_infix(n, op, &a, r, expected) {
            return t;
        }
        let b = self.expr(r, Expected::Nothing);
        if op == "^^^" {
            return self.bits(n, op, (&a, Some(l)), (&b, Some(r)));
        }
        self.member_operator(n, &format!("({op})"), &[a, b])
            .unwrap_or_else(|| self.unknown_operator(n, op))
    }

    // Keywords ------------------------------------------------------------------------

    /// The type of a branch of an expression whose earlier branches have the type `joined`.
    fn branch(&mut self, node: &CstNode, expected: Expected, joined: &mut Option<Ty>) {
        if let Expected::Want(w) = expected {
            self.want(node, w);
            *joined = Some(w.clone());
            return;
        }
        match joined {
            Some(t) if !self.is_unsolved(t) => {
                let t = t.clone();
                self.want(node, &t);
            }
            _ => {
                let t = self.expr(node, expected);
                match joined {
                    Some(j) => {
                        let j = j.clone();
                        self.same(node, &j, &t);
                    }
                    None if t != Ty::Undetermined => *joined = Some(t),
                    None => {}
                }
            }
        }
    }

    fn keyword(&mut self, n: &CstNode, expected: Expected) -> Ty {
        let nothing = Expected::Nothing;
        if let Some(e) = n.child_rule("IfExpr") {
            let mut joined = None;
            let blocks = e.child_rules("BlockAt");
            let elifs = e.child_rules("ElifBranch");
            let conditions =
                std::iter::once(blocks).chain(elifs.iter().map(|b| b.child_rules("BlockAt")));
            for pair in conditions {
                if let [c, body] = pair.as_slice() {
                    self.want(c, &Ty::con(BOOL));
                    self.branch(body, expected, &mut joined);
                }
            }
            return match e
                .child_rule("ElseBranch")
                .and_then(|b| b.child_rule("BlockAt"))
            {
                Some(body) => {
                    self.branch(body, expected, &mut joined);
                    joined.unwrap_or(Ty::Undetermined)
                }
                None => Ty::con(UNIT),
            };
        }
        if let Some(e) = n.child_rule("MatchExpr") {
            let (Some(value), Some(clauses)) = (e.child_rule("BlockAt"), e.child_rule("Clauses"))
            else {
                return Ty::Undetermined;
            };
            let t = self.expr(value, nothing);
            return self.clauses(clauses, &t, expected, None);
        }
        if let Some(e) = n.child_rule("TryExpr") {
            let blocks = e.child_rules("BlockAt");
            let mut joined = None;
            if let Some(body) = blocks.first() {
                self.branch(body, expected, &mut joined);
            }
            if let Some(clauses) = e.child_rule("Clauses") {
                self.handlers(clauses);
                return self.clauses(clauses, &Ty::con(EXN), expected, joined);
            }
            if let Some(last) = blocks.get(1) {
                self.expr(last, nothing);
            }
            return joined.unwrap_or(Ty::Undetermined);
        }
        if n.has_token("while") {
            if let [c, body] = n.child_rules("BlockAt").as_slice() {
                self.want(c, &Ty::con(BOOL));
                self.expr(body, nothing);
            }
            return Ty::con(UNIT);
        }
        if let Some(e) = n.child_rule("ForExpr") {
            let mark = self.locals.len();
            self.for_variable(e);
            if let Some(body) = e
                .child_rule("ForBody")
                .and_then(|b| b.child_rule("BlockAt"))
            {
                self.expr(body, nothing);
            }
            self.locals.truncate(mark);
            return Ty::con(UNIT);
        }
        if let Some(la) = n.child_rule("LetAt") {
            let mark = self.locals.len();
            self.let_at(la);
            let t = n
                .child_rule("BlockAt")
                .map_or(Ty::Undetermined, |b| self.tail(b, expected));
            self.locals.truncate(mark);
            return t;
        }
        let context = match expected {
            Expected::Hint(e) | Expected::Want(e) => self.s.shallow(e),
            Expected::Nothing => Ty::Undetermined,
        };
        if let Some(clauses) = n.child_rule("Clauses") {
            let arg = self.s.fresh();
            let result = self.s.fresh();
            self.hint(&Ty::arrow(arg.clone(), result.clone()), &context);
            let t = self.lambda_body(&result, expected, |s, e| s.clauses(clauses, &arg, e, None));
            return Ty::arrow(arg, t);
        }
        if n.has_token("fun") {
            return self.lambda(n, context, expected);
        }
        self.undetermined(n, "a keyword expression".to_owned())
    }

    /// The type of the body of a function whose context says that it returns `result`.
    fn lambda_body(
        &mut self,
        result: &Ty,
        expected: Expected,
        body: impl FnOnce(&mut Self, Expected) -> Ty,
    ) -> Ty {
        match (expected, self.is_unsolved(result)) {
            (Expected::Want(_), false) => {
                body(self, Expected::Want(result));
                result.clone()
            }
            (_, false) => body(self, Expected::Hint(result)),
            _ => body(self, Expected::Nothing),
        }
    }

    fn lambda(&mut self, n: &CstNode, context: Ty, expected: Expected) -> Ty {
        let mark = self.locals.len();
        let mut context = context;
        let mut params = Vec::new();
        for p in n.child_rules("AtomicPattern") {
            let (dom, cod) = match context {
                Ty::Pi { dom, cod, .. } => (*dom, self.s.shallow(&cod)),
                _ => (Ty::Undetermined, Ty::Undetermined),
            };
            let t = if dom == Ty::Undetermined {
                self.s.fresh()
            } else {
                dom
            };
            self.pattern(p, &t);
            params.push(t);
            context = cod;
        }
        let result = if context == Ty::Undetermined {
            self.s.fresh()
        } else {
            context
        };
        let t = match n.child_rule("BlockAt") {
            Some(body) => self.lambda_body(&result, expected, |s, e| s.expr(body, e)),
            None => Ty::Undetermined,
        };
        self.locals.truncate(mark);
        Ty::arrows(params, t)
    }

    fn clauses(
        &mut self,
        n: &CstNode,
        value: &Ty,
        expected: Expected,
        mut joined: Option<Ty>,
    ) -> Ty {
        self.each_clause(n, value, |s, body| s.branch(body, expected, &mut joined));
        joined.unwrap_or(Ty::Undetermined)
    }

    fn each_clause(&mut self, n: &CstNode, value: &Ty, mut body: impl FnMut(&mut Self, &CstNode)) {
        for c in n
            .child_rule("ClausesAt")
            .map(|c| c.child_rules("Clause"))
            .unwrap_or_default()
        {
            let mark = self.locals.len();
            if let Some(p) = c.child_rule("Pattern") {
                self.pattern(p, value);
            }
            if let Some(guard) = c.child_rule("TypedExpr") {
                self.want(guard, &Ty::con(BOOL));
            }
            if let Some(b) = c.child_rule("BlockAt") {
                body(self, b);
            }
            self.locals.truncate(mark);
        }
    }

    /// Bind the variable of a `for` loop and check what it ranges over.
    fn for_variable(&mut self, e: &CstNode) -> Ty {
        let bounds = e.child_rules("TypedExpr");
        let mut over = Ty::Undetermined;
        let item = if bounds.is_empty() {
            match e.child_rule("BlockAt") {
                Some(b) => {
                    over = self.expr(b, Expected::Nothing);
                    self.item_of(b, &over)
                }
                None => Ty::Undetermined,
            }
        } else {
            for b in bounds {
                self.want(b, &Ty::con(INT));
            }
            Ty::con(INT)
        };
        if let Some(p) = e.child_rule("Pattern") {
            self.pattern(p, &item);
        }
        over
    }

    /// The type of the items of a collection.
    fn item_of(&mut self, node: &CstNode, ty: &Ty) -> Ty {
        let t = self.s.shallow(ty);
        for con in [LIST, ARRAY, SEQ, "Set", RESIZE_ARRAY] {
            if let Some(item) = argument_of(&t, con) {
                return item.clone();
            }
        }
        match &t {
            Ty::Con(c) if c == STRING => Ty::con(CHAR),
            Ty::Undetermined => t,
            _ => self.undetermined(node, format!("the items of `{t}`")),
        }
    }

    // Let bindings --------------------------------------------------------------------

    pub(super) fn let_at(&mut self, la: &CstNode) {
        let bindings = la.child_rules("Binding");
        let recursive = la.has_token("rec") || bindings.len() > 1;
        let mark = self.locals.len();
        let is_fn = |b: &CstNode| is_fn_binding(b) || (recursive && is_rec_lambda_binding(b));
        let functions: Vec<(&CstNode, String, Ty)> = bindings
            .iter()
            .filter(|b| is_fn(b))
            .map(|&b| {
                let name = Self::function_name(b).unwrap_or_default();
                let ty = if let Some((_, partial)) = crate::lower::binding_active_pattern(b)
                    && partial
                {
                    let arity = crate::lower::parse_binding_head(b)
                        .map_or(1, |(_, p, ..)| p.len())
                        .max(1);
                    let params = (0..arity).map(|_| self.s.fresh()).collect();
                    Ty::arrows(params, of(OPTION, self.s.fresh()))
                } else {
                    self.s.fresh()
                };
                (b, name, ty)
            })
            .collect();
        if recursive {
            for (_, name, t) in &functions {
                self.locals.push((name.clone(), Scheme::mono(t.clone())));
            }
        }
        for (b, _, t) in &functions {
            let f = self.function(b);
            self.same(b, t, &f);
        }
        self.locals.truncate(mark);
        let schemes: Vec<(String, Scheme)> = functions
            .into_iter()
            .map(|(b, name, t)| (name, self.generalize(&t, b.has_token("inline"))))
            .collect();
        self.locals.extend(schemes);
        for b in bindings.into_iter().filter(|b| !is_fn(b)) {
            let bound = self.value_binding(b);
            self.locals.extend(bound);
        }
    }

    /// The name of the function that a binding defines.
    pub(super) fn function_name(b: &CstNode) -> Option<String> {
        crate::lower::parse_binding_head(b).map(|(name, ..)| name)
    }

    /// The variables of the pattern on the left of a value binding.
    pub(super) fn value_binding(&mut self, b: &CstNode) -> Vec<(String, Scheme)> {
        let t = self.s.fresh();
        let mark = self.locals.len();
        let pattern = b.child_rule("HeadPattern");
        if let Some(p) = pattern {
            self.pattern(p, &t);
        }
        let mut bound = self.locals.split_off(mark);
        let Some(body) = b.child_rule("Block") else {
            return bound;
        };
        if self.is_unsolved(&t) {
            let value = self.expr(body, Expected::Nothing);
            self.same(b, &t, &value);
        } else {
            self.want(body, &t);
        }
        if let [(name, scheme)] = bound.as_mut_slice()
            && !b.has_token("mutable")
            && is_value(body)
            && pattern.and_then(Self::pattern_variable).as_ref() == Some(name)
        {
            *scheme = self.generalize(&scheme.ty.clone(), false);
        }
        bound
    }

    /// The type of the function that a binding defines, before it is generalized.
    pub(super) fn function(&mut self, b: &CstNode) -> Ty {
        let mark = self.locals.len();
        let head = b.child_rule("HeadPattern");
        let result = head
            .and_then(|h| h.find_first("PatternTyped"))
            .and_then(|p| p.child_rule("TypeWithConstraints"))
            .map(|a| self.annotation(a));
        let params: Vec<Ty> = head
            .and_then(|h| h.find_first("PatternApp"))
            .map(|p| p.child_rules("AtomicPattern"))
            .unwrap_or_default()
            .into_iter()
            .map(|p| {
                let t = self.s.fresh();
                self.pattern(p, &t);
                t
            })
            .collect();
        let t = self.body(b.child_rule("Block"), result);
        self.locals.truncate(mark);
        Ty::arrows(params, t)
    }

    /// The type of a body with the result type `result`, if it has an annotation.
    pub(super) fn body(&mut self, body: Option<&CstNode>, result: Option<Ty>) -> Ty {
        match (body, result) {
            (Some(b), Some(r)) => {
                self.want(b, &r);
                r
            }
            (Some(b), None) => self.expr(b, Expected::Nothing),
            (None, r) => r.unwrap_or(Ty::Undetermined),
        }
    }

    // Applications --------------------------------------------------------------------

    /// The type of `f` applied to values of the types `args`.
    fn apply_type(&mut self, node: &CstNode, f: &Ty, args: &[Ty]) -> Ty {
        args.iter()
            .fold(f.clone(), |f, arg| match self.s.shallow(&f) {
                Ty::Pi { dom, cod, .. } => {
                    let failures = self.failures;
                    self.drop_defaults(&dom, arg);
                    let (d, a) = (self.s.shallow(&dom), self.s.shallow(arg));
                    // A conversion of a value without a place of its own is not recorded.
                    if !self.is_subtype(node, &d, &a) {
                        self.same(node, &d, &a);
                    }
                    if self.failures == failures {
                        *cod
                    } else {
                        Ty::Undetermined
                    }
                }
                Ty::Meta(m) => {
                    let result = self.s.fresh();
                    self.same(node, &Ty::Meta(m), &Ty::arrow(arg.clone(), result.clone()));
                    result
                }
                Ty::Undetermined => Ty::Undetermined,
                t => self.undetermined(node, format!("the call of a value of the type `{t}`")),
            })
    }

    /// Take `obj`, `seq` and the interfaces of the inputs from the arguments of the type that the context needs: the items of an
    /// `obj list` become an `obj`, and so does the `1` of `Some 1` for an `obj option`.
    fn want_arguments(&mut self, result: &Ty, expected: Expected) {
        let Expected::Want(wanted) = expected else {
            return;
        };
        let mut open = vec![(result.clone(), wanted.clone())];
        while let Some((r, w)) = open.pop() {
            let (r, w) = (self.s.shallow(&r), self.s.shallow(&w));
            let ((head, own), (wanted_head, wanted)) = (r.spine(), w.spine());
            if head != wanted_head || own.len() != wanted.len() {
                continue;
            }
            for (o, w) in own.into_iter().zip(wanted) {
                let (o, w) = (self.s.shallow(o), self.s.shallow(w));
                if !matches!(o, Ty::Meta(_)) {
                    open.push((o, w));
                } else if matches!(w.head_con(), Some(OBJ | SEQ)) || self.is_interface(&w) {
                    let _ = unify(&mut self.s, &o, &w);
                }
            }
        }
    }

    /// The type of `f` applied to the expressions `args`.
    fn apply(&mut self, node: &CstNode, f: &Ty, args: &[&CstNode], expected: Expected) -> Ty {
        let mut doms = Vec::with_capacity(args.len());
        let mut result = self.s.shallow(f);
        for _ in args {
            result = match result {
                Ty::Pi { dom, cod, .. } => {
                    doms.push(*dom);
                    self.s.shallow(&cod)
                }
                Ty::Meta(m) => {
                    let (d, r) = (self.s.fresh(), self.s.fresh());
                    self.same(node, &Ty::Meta(m), &Ty::arrow(d.clone(), r.clone()));
                    doms.push(d);
                    r
                }
                Ty::Undetermined => Ty::Undetermined,
                t => self.undetermined(node, format!("the call of a value of the type `{t}`")),
            };
        }
        self.hint_result(&result, expected);
        self.want_arguments(&result, expected);
        let mut failed = false;
        for (i, arg) in args.iter().enumerate() {
            match doms.get(i) {
                Some(d) => {
                    let failures = self.failures;
                    self.want(arg, d);
                    failed |= self.failures > failures && !is_lambda(arg);
                }
                None => {
                    self.expr(arg, Expected::Nothing);
                }
            }
        }
        if failed { Ty::Undetermined } else { result }
    }

    fn application(&mut self, n: &CstNode, expected: Expected) -> Ty {
        let Some(head) = n.child_rule("AppHead") else {
            return Ty::Undetermined;
        };
        let args = n.child_rules("ArgExpr");
        if let [arg] = args.as_slice()
            && let Some(body) = core_of(arg).child_rule("BraceBody")
            && core_of(arg).kind == "AtomCore"
            && body.child_rule("ObjectExpr").is_none()
            && body.child_rule("RecordExprFieldsAt").is_none()
        {
            return self.computation(head, body);
        }
        if let Some(path) = head.child_rule("Atomic").and_then(atomic_simple_path)
            && self.local(&path[0]).is_none()
            && let Some(t) = self.builtin_call(n, &path, &args, expected)
        {
            return t;
        }
        if let Some(path) = head.child_rule("Atomic").and_then(atomic_simple_path)
            && self.local(&path[0]).is_none()
            && is_hash_set(&path)
            && self.path_type(&path).is_none()
            && let [arg] = args.as_slice()
        {
            let arg_ty = self.expr(arg, Expected::Nothing);
            let elem_ty = self
                .collection_elem_ty(&arg_ty)
                .unwrap_or_else(|| self.s.fresh());
            let ret = of(HASH_SET, elem_ty);
            self.table
                .record(place_of(head), Ty::arrow(arg_ty, ret.clone()));
            return ret;
        }
        if let Some(path) = head.child_rule("Atomic").and_then(atomic_simple_path)
            && self.local(&path[0]).is_none()
            && let Some(r) = self.names.resolve_name(&path)
            && let Some(specs) = self.param_specs(r.symbol()).map(<[ParamSpec]>::to_vec)
            && (specs.iter().any(|s| s.optional) || args_have_named_arg(&args, &specs))
        {
            let f = self.expr(head, Expected::Nothing);
            return self.apply_with_specs(n, &f, &specs, &args, expected);
        }
        let f = self.expr(head, Expected::Nothing);
        if self.s.shallow(&f) == Ty::Undetermined
            && args.len() == 1
            && let Some(at) = head.child_rule("Atomic")
            && let Some(core) = at.child_rule("AtomCore")
            && let pfs = at.child_rules("PostFix")
            && let Some((last_pf, before_pfs)) = pfs.split_last()
            && let Some(dt) = last_pf.child_rule("DotTarget")
        {
            let recv_place = match before_pfs.last() {
                Some(prev) => (place_of(at).0, place_of(prev).1),
                None => place_of(core),
            };
            if let Some(recv_ty) = self.table.get(recv_place).cloned()
                && let Some(cands) = self.member_overloads(&recv_ty, &dot_target_name(dt))
            {
                let arg_ty = self.expr(args[0], Expected::Nothing);
                let (chosen_fn, ret) = self.choose_overload(n, &cands, &arg_ty);
                self.table.record(place_of(head), chosen_fn);
                return ret;
            }
        }
        self.apply(n, &f, &args, expected)
    }

    fn member_overloads(&mut self, receiver: &Ty, name: &str) -> Option<Vec<Ty>> {
        let t = self.s.shallow(receiver);
        let mut visited = BTreeSet::new();
        let mut cur = t;
        loop {
            let (head, args) = cur.spine();
            let Ty::Con(con) = head else {
                return None;
            };
            if !visited.insert(con.clone()) {
                return None;
            }
            let def = self.type_def(con)?;
            let params: BTreeMap<String, Ty> = def
                .params
                .iter()
                .cloned()
                .zip(args.into_iter().cloned())
                .collect();
            if let Some(schemes) = def.overloads.get(name).cloned() {
                let writtens = def.overload_written.get(name).cloned().unwrap_or_default();
                let tys = schemes
                    .into_iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let w = writtens.get(i).cloned().unwrap_or_default();
                        let s = Scheme {
                            vars: s
                                .vars
                                .into_iter()
                                .filter(|v| !params.contains_key(v))
                                .collect(),
                            ty: s.ty.subst_vars(&params),
                        };
                        let w: Vec<Ty> = w.iter().map(|t| t.subst_vars(&params)).collect();
                        self.instantiate(name, &s, &w, None)
                    })
                    .collect();
                return Some(tys);
            }
            let base = def.bases.first()?.subst_vars(&params);
            cur = base;
        }
    }

    fn choose_overload(&mut self, node: &CstNode, cands: &[Ty], arg_ty: &Ty) -> (Ty, Ty) {
        let arg_ty = self.s.shallow(arg_ty);
        if arg_ty == Ty::Undetermined {
            return (Ty::Undetermined, Ty::Undetermined);
        }
        let mut matching = Vec::new();
        for cand in cands {
            if let Ty::Pi { dom, cod, .. } = self.s.shallow(cand) {
                let mut trial = self.s.clone();
                if unify(&mut trial, &dom, &arg_ty).is_ok() {
                    matching.push((*dom, *cod));
                }
            }
        }
        if matching.len() == 1 {
            let (dom, cod) = matching.into_iter().next().unwrap();
            self.same(node, &dom, &arg_ty);
            let cod = self.s.shallow(&cod);
            let fn_ty = Ty::arrow(self.s.shallow(&dom), cod.clone());
            return (fn_ty, cod);
        }
        (Ty::Undetermined, Ty::Undetermined)
    }

    fn member_specs(&mut self, receiver: &Ty, name: &str) -> Option<Vec<ParamSpec>> {
        let t = self.s.shallow(receiver);
        let mut visited = BTreeSet::new();
        let mut cur = t;
        loop {
            let (head, args) = cur.spine();
            let Ty::Con(con) = head else {
                return None;
            };
            if !visited.insert(con.clone()) {
                return None;
            }
            let def = self.type_def(con)?;
            if let Some(specs) = def.member_param_specs.get(name) {
                return Some(specs.clone());
            }
            let params: BTreeMap<String, Ty> = def
                .params
                .iter()
                .cloned()
                .zip(args.into_iter().cloned())
                .collect();
            let base = def.bases.first()?.subst_vars(&params);
            cur = base;
        }
    }

    fn apply_with_specs(
        &mut self,
        node: &CstNode,
        f: &Ty,
        specs: &[ParamSpec],
        raw_args: &[&CstNode],
        expected: Expected,
    ) -> Ty {
        let (dom, result) = match self.s.shallow(f) {
            Ty::Pi { dom, cod, .. } => (*dom, self.s.shallow(&cod)),
            Ty::Meta(m) => {
                let (d, r) = (self.s.fresh(), self.s.fresh());
                self.same(node, &Ty::Meta(m), &Ty::arrow(d.clone(), r.clone()));
                (d, r)
            }
            Ty::Undetermined => {
                for a in raw_args {
                    self.expr(a, Expected::Nothing);
                }
                return Ty::Undetermined;
            }
            t => {
                for a in raw_args {
                    self.expr(a, Expected::Nothing);
                }
                return self.undetermined(node, format!("the call of a value of the type `{t}`"));
            }
        };
        let slot_tys: Vec<Ty> = if specs.len() == 1 {
            vec![dom]
        } else {
            let shallow_dom = self.s.shallow(&dom);
            if let Some(items) = tuple_items(&shallow_dom)
                && items.len() == specs.len()
            {
                items.into_iter().cloned().collect()
            } else {
                let fresh: Vec<Ty> = (0..specs.len()).map(|_| self.s.fresh()).collect();
                self.same(node, &dom, &tuple(fresh.clone()));
                fresh
            }
        };
        self.hint_result(&result, expected);
        self.want_arguments(&result, expected);
        let mut pos_idx = 0usize;
        let mut failed = false;
        for arg in raw_args {
            if let Some((name, is_opt_q, val_node)) = parse_named_arg(arg)
                && (is_opt_q || specs.iter().any(|s| s.name == name))
            {
                if let Some(slot) = specs.iter().position(|s| s.name == name) {
                    let wanted = if is_opt_q {
                        of(OPTION, slot_tys[slot].clone())
                    } else {
                        slot_tys[slot].clone()
                    };
                    let failures = self.failures;
                    self.want(val_node, &wanted);
                    failed |= self.failures > failures && !is_lambda(val_node);
                } else {
                    self.expr(val_node, Expected::Nothing);
                }
            } else if let Some(slot_ty) = slot_tys.get(pos_idx) {
                let failures = self.failures;
                self.want(arg, slot_ty);
                failed |= self.failures > failures && !is_lambda(arg);
                pos_idx += 1;
            } else {
                self.expr(arg, Expected::Nothing);
            }
        }
        if failed { Ty::Undetermined } else { result }
    }

    /// The type of a call of a function that the lowering knows, whose operation depends on
    /// the types of the arguments or on a format.
    fn builtin_call(
        &mut self,
        n: &CstNode,
        path: &[String],
        args: &[&CstNode],
        expected: Expected,
    ) -> Option<Ty> {
        let name = match path {
            [name] if !self.names.is_defined(name) => name.as_str(),
            [module, name] if module == "Printf" && name != "failwithf" => name.as_str(),
            _ if crate::lower::qualified_failwithf(path)
                && self.names.resolve_name(path).is_none() =>
            {
                "failwithf"
            }
            _ => return None,
        };
        if FORMATS.contains(&name) {
            let (format, rest) = args.split_first()?;
            let Some(text) = string_literal(format).map(str::to_owned) else {
                for a in args {
                    self.expr(a, Expected::Nothing);
                }
                return Some(Ty::Undetermined);
            };
            self.expr(format, Expected::Nothing);
            let result = match name {
                "sprintf" => Ty::con(STRING),
                "failwithf" | "invalidOpf" => self.s.fresh(),
                _ => Ty::con(UNIT),
            };
            let (f, shown) = self.format_type(&text, result);
            let t = self.apply(n, &f, rest, expected);
            for (i, spec) in shown {
                if let Some(arg) = rest.get(i) {
                    let ty = self.table.get(place_of(arg)).cloned();
                    self.choose_by(arg, &format!("%{spec}"), &ty.unwrap_or(Ty::Undetermined));
                }
            }
            return Some(t);
        }
        let f = self.builtin(path)?;
        let t = self.apply(n, &f, args, expected);
        if CHOSEN_BY_ARGUMENT.contains(&name)
            && let Some(arg) = args.first()
        {
            let ty = self.table.get(place_of(arg)).cloned();
            self.choose_by(n, name, &ty.unwrap_or(Ty::Undetermined));
        }
        Some(t)
    }

    /// The type of the function that a format string makes, and the arguments that are shown
    /// by their types.
    fn format_type(&mut self, format: &str, result: Ty) -> (Ty, Vec<(usize, char)>) {
        let mut args = Vec::new();
        let mut shown = Vec::new();
        for (spec, stars) in conversions(format) {
            args.extend((0..stars).map(|_| Ty::con(INT)));
            args.push(match spec {
                'd' | 'i' | 'u' | 'x' | 'X' | 'o' | 'B' => self.number(INT),
                'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 'M' => self.number(FLOAT),
                's' => Ty::con(STRING),
                'c' => Ty::con(CHAR),
                'b' => Ty::con(BOOL),
                'A' | 'O' => {
                    shown.push((args.len(), spec));
                    self.s.fresh()
                }
                _ => Ty::Undetermined,
            });
        }
        (Ty::arrows(args, result), shown)
    }

    /// The type of a function that F# defines and the library here does not.
    fn builtin(&mut self, path: &[String]) -> Option<Ty> {
        if matches!(
            path.iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice(),
            ["lock"] | ["Operators", "lock"] | ["Microsoft", "FSharp", "Core", "Operators", "lock"]
        ) {
            let ret = self.s.fresh();
            return Some(Ty::arrows(
                vec![self.s.fresh(), Ty::arrow(Ty::con(UNIT), ret.clone())],
                ret,
            ));
        }
        let [name] = path else {
            return None;
        };
        let con = Ty::con;
        Some(match name.as_str() {
            "string" => Ty::arrow(self.s.fresh(), con(STRING)),
            "int" | "int32" => Ty::arrow(self.s.fresh(), con(INT)),
            "int64" | "int16" | "sbyte" | "byte" | "uint16" | "uint32" | "uint64" | "nativeint"
            | "unativeint" | "bigint" => Ty::arrow(self.s.fresh(), con(name)),
            "int8" => Ty::arrow(self.s.fresh(), con("sbyte")),
            "uint8" => Ty::arrow(self.s.fresh(), con("byte")),
            "uint" => Ty::arrow(self.s.fresh(), con("uint32")),
            "float" | "double" => Ty::arrow(self.s.fresh(), con(FLOAT)),
            "float32" | "single" => Ty::arrow(self.s.fresh(), con(FLOAT32)),
            "char" => Ty::arrow(self.s.fresh(), con(CHAR)),
            "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh"
            | "tanh" | "exp" | "log" | "log10" | "ceil" | "floor" | "round" | "truncate" => {
                let t = self.number(FLOAT);
                Ty::arrow(t.clone(), t)
            }
            "atan2" => Ty::arrows(vec![con(FLOAT), con(FLOAT)], con(FLOAT)),
            "nan" | "infinity" => con(FLOAT),
            "compare" => {
                let t = self.s.fresh();
                Ty::arrows(vec![t.clone(), t], con(INT))
            }
            "min" | "max" => {
                let t = self.s.fresh();
                Ty::arrows(vec![t.clone(), t.clone()], t)
            }
            "hash" | "sign" => Ty::arrow(self.s.fresh(), con(INT)),
            "ref" => {
                let t = self.s.fresh();
                Ty::arrow(t.clone(), of(REF, t))
            }
            "exit" => Ty::arrow(con(INT), self.s.fresh()),
            "isNull" => Ty::arrow(self.s.fresh(), con(BOOL)),
            "abs" => {
                let t = self.number(INT);
                Ty::arrow(t.clone(), t)
            }
            "pown" => {
                let t = self.number(INT);
                Ty::arrows(vec![t.clone(), con(INT)], t)
            }
            _ => return None,
        })
    }

    fn app_head(&mut self, n: &CstNode, expected: Expected) -> Ty {
        if let Some(new) = n.child_rule("NewExpr") {
            let ty = new
                .child_rule("AppType")
                .map_or(Ty::Undetermined, |t| self.annotation(t));
            let Some(arg) = new.child_rule("Atomic") else {
                return ty;
            };
            let Some(f) = class_path(new).and_then(|path| self.path_type(&path)) else {
                if let Some(path) = class_path(new)
                    && is_system_string_ctor(&path)
                {
                    self.expr(arg, Expected::Nothing);
                    return Ty::con(STRING);
                }
                if let Some(path) = class_path(new)
                    && is_string_builder(&path)
                {
                    self.expr(arg, Expected::Nothing);
                    return Ty::con(STRING_BUILDER);
                }
                if let Some(path) = class_path(new)
                    && is_string_reader(&path)
                {
                    self.want(arg, &Ty::con(STRING));
                    return Ty::con(TEXT_READER);
                }
                if let Some(path) = class_path(new)
                    && self.is_regex_path(&path)
                {
                    self.expr(arg, Expected::Nothing);
                    return Ty::con(REGEX);
                }
                if let Some(path) = class_path(new)
                    && is_hash_set(&path)
                {
                    let arg_ty = self.expr(arg, Expected::Nothing);
                    if argument_of(&ty, HASH_SET).is_some() {
                        return ty;
                    }
                    let elem_ty = self
                        .collection_elem_ty(&arg_ty)
                        .unwrap_or_else(|| self.s.fresh());
                    return of(HASH_SET, elem_ty);
                }
                if let Some(path) = class_path(new)
                    && is_resize_array(&path)
                {
                    let arg_ty = self.expr(arg, Expected::Nothing);
                    if argument_of(&ty, RESIZE_ARRAY).is_some() {
                        return ty;
                    }
                    let elem_ty = self
                        .collection_elem_ty(&arg_ty)
                        .unwrap_or_else(|| self.s.fresh());
                    return of(RESIZE_ARRAY, elem_ty);
                }
                if let Some(path) = class_path(new)
                    && is_dictionary(&path)
                {
                    self.expr(arg, Expected::Nothing);
                    if two_arguments_of(&ty, DICTIONARY).is_some() {
                        return ty;
                    }
                    return Ty::apps(Ty::con(DICTIONARY), vec![self.s.fresh(), self.s.fresh()]);
                }
                self.expr(arg, Expected::Nothing);
                return ty;
            };
            // The argument has the types of the parameters of the constructor.
            let made = self.apply(new, &f, &[arg], Expected::Hint(&ty));
            if ty == Ty::Undetermined {
                return made;
            }
            if made != Ty::Undetermined {
                self.same(new, &made, &ty);
            }
            return ty;
        }
        let t = n
            .child_rule("AppExpr")
            .or_else(|| n.child_rule("KeywordExpr"))
            .map_or(Ty::Undetermined, |e| self.expr(e, Expected::Nothing));
        if n.has_token("lazy") {
            of(LAZY, t)
        } else if n.has_token("assert") {
            Ty::con(UNIT)
        } else if n.has_token("upcast") {
            // The context converts the value.
            t
        } else if let Expected::Want(wanted) = expected {
            // The lowering casts to the recorded type.
            wanted.clone()
        } else {
            self.undetermined(n, "a cast".to_owned())
        }
    }

    // Names and members ---------------------------------------------------------------

    /// The type of the definition that `path` names outside the local variables.
    fn path_type(&mut self, path: &[String]) -> Option<Ty> {
        self.path_type_with(path, None)
    }

    /// Like [`Infer::path_type`], for the expression and its type arguments.
    fn path_type_with(
        &mut self,
        path: &[String],
        args: Option<(&CstNode, &CstNode)>,
    ) -> Option<Ty> {
        if matches!(
            path.iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice(),
            ["lock"] | ["Operators", "lock"] | ["Microsoft", "FSharp", "Core", "Operators", "lock"]
        ) && self.names.resolve_name(path).is_none()
            && let Some(t) = self.builtin(path)
        {
            return Some(t);
        }
        if let [name] = path
            && !self.names.is_defined(name)
            && let Some(t) = self.builtin(path)
        {
            return Some(t);
        }
        if let Some(t) = self.literal(path) {
            return Some(t);
        }
        if let Some((module, name)) = self.names.library_name(path)
            && let Some(t) = self.sum_type(module, &name)
        {
            return Some(t);
        }
        if let Some(r) = self.names.resolve_name(path) {
            let Some(scheme) = self.value(r.symbol()).cloned() else {
                return Some(Ty::Undetermined);
            };
            if path == ["seq"] && scheme.ty == Ty::con(SEQ_BUILDER) {
                let of_items = of(SEQ, self.s.fresh());
                return Some(Ty::arrow(of_items.clone(), of_items));
            }
            let written = self.written(r.symbol()).to_vec();
            let name = path.last().map_or("", String::as_str);
            return Some(self.instantiate(name, &scheme, &written, args));
        }
        if let Some(t) = self.constructor(path) {
            return Some(t);
        }
        if path == ["reraise"] {
            return Some(Ty::arrow(Ty::con(UNIT), self.s.fresh()));
        }
        if exception_type(path).is_some() {
            return Some(Ty::arrow(self.s.fresh(), Ty::con(EXN)));
        }
        // The embedded library is written over primitives.
        let [name] = path else {
            return None;
        };
        let sym = name
            .starts_with("__mimoid_")
            .then(|| qualified_symbol(&ModulePath::from_dotted("Primitives"), name))?;
        let scheme = self.value(&sym).cloned()?;
        Some(scheme.instantiate(&mut self.s))
    }

    /// The type of `sum` and `sumBy`, which add numbers of any type.
    fn sum_type(&mut self, module: &str, name: &str) -> Option<Ty> {
        let collection = match module {
            "List" => LIST,
            "Array" => ARRAY,
            "Seq" => SEQ,
            _ => return None,
        };
        match name {
            "sum" => {
                let item = self.number(INT);
                Some(Ty::arrow(of(collection, item.clone()), item))
            }
            "sumBy" => {
                let (item, key) = (self.s.fresh(), self.number(INT));
                let projection = Ty::arrow(item.clone(), key.clone());
                Some(Ty::arrows(vec![projection, of(collection, item)], key))
            }
            _ => None,
        }
    }

    fn atomic(&mut self, n: &CstNode, expected: Expected) -> Ty {
        let Some(core) = n.child_rule("AtomCore") else {
            return Ty::Undetermined;
        };
        let postfixes = n.child_rules("PostFix");
        let base = atomic_base_ident(core).filter(|b| self.local(b).is_none());
        let (mut ty, mut rest, mut pending_specs) = match base {
            Some(base) => self.static_path(core, base, &postfixes, n, expected),
            None => (
                self.expr(core, Expected::Nothing),
                postfixes.as_slice(),
                None,
            ),
        };
        let start = place_of(n).0;
        let mut last_member: Option<(Ty, String)> = None;
        while let Some((p, tail)) = rest.split_first() {
            let last = if tail.is_empty() {
                expected
            } else {
                Expected::Nothing
            };
            if p.has_token("(")
                && let Some(specs) = pending_specs.take()
                && (specs.iter().any(|s| s.optional)
                    || args_have_named_arg(&paren_arg_nodes(p), &specs))
            {
                last_member = None;
                let args = paren_arg_nodes(p);
                ty = self.apply_with_specs(p, &ty, &specs, &args, last);
            } else if p.has_token("(")
                && self.s.shallow(&ty) == Ty::Undetermined
                && let Some((recv_ty, mname)) = last_member.take()
                && let Some(cands) = self.member_overloads(&recv_ty, &mname)
            {
                let arg_ty = match p
                    .child_rule("ParenBody")
                    .and_then(|b| b.child_rule("BlockAt"))
                {
                    Some(ba) => self.expr(ba, Expected::Nothing),
                    None => Ty::con(UNIT),
                };
                let (_, ret) = self.choose_overload(p, &cands, &arg_ty);
                ty = ret;
            } else {
                if let Some(target) = p.child_rule("DotTarget") {
                    let mname = dot_target_name(target);
                    pending_specs = self.member_specs(&ty, &mname);
                    last_member = Some((ty.clone(), mname));
                } else if p.child_rule("TypeArgsAdj").is_none() {
                    pending_specs = None;
                    last_member = None;
                }
                ty = self.postfix(p, &ty, last);
            }
            self.table.record((start, place_of(p).1), ty.clone());
            rest = tail;
        }
        ty
    }

    /// The type of the longest path of names at the start of an atomic expression that is
    /// defined outside the local variables, and the postfixes after it.
    fn static_path<'n>(
        &mut self,
        core: &CstNode,
        base: String,
        postfixes: &'n [&'n CstNode],
        n: &CstNode,
        expected: Expected,
    ) -> (Ty, &'n [&'n CstNode], Option<Vec<ParamSpec>>) {
        let is_name = |p: &&&CstNode| {
            p.child_rule("DotTarget").is_some() || p.child_rule("TypeArgsAdj").is_some()
        };
        let names = &postfixes[..postfixes.iter().take_while(is_name).count()];
        let path = self.names.path_of_names(base, names);
        // The number of postfixes that each prefix of the path takes.
        let dots = names.iter().enumerate();
        let dots = dots.filter(|(_, p)| p.child_rule("DotTarget").is_some());
        let taken: Vec<usize> = std::iter::once(0).chain(dots.map(|(i, _)| i + 1)).collect();
        let span_to = |after: usize| match after {
            0 => place_of(n),
            _ => (place_of(n).0, place_of(names[after - 1]).1),
        };
        if let Some(end) = (1..=path.len()).find(|&end| is_lazy_create(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let mut args = names[..after].iter();
            let item = match args.find_map(|p| p.child_rule("TypeArgsAdj")?.find_first("Type")) {
                Some(t) => self.annotation(t),
                None => self.s.fresh(),
            };
            let make = Ty::arrow(Ty::con(UNIT), item.clone());
            let t = Ty::arrow(make, of(LAZY, item));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_unchecked_defaultof(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let mut args = names[..after].iter();
            let item = match args.find_map(|p| {
                p.child_rule("DotTarget")
                    .and_then(|d| d.child_rule("TypeArgsAdj"))
                    .or_else(|| p.child_rule("TypeArgsAdj"))?
                    .find_first("Type")
            }) {
                Some(t) => self.annotation(t),
                None => self.s.fresh(),
            };
            self.table.record(span_to(after), item.clone());
            return (item, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_string_join(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(self.s.fresh(), Ty::con(STRING));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_string_concat(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(self.s.fresh(), Ty::con(STRING));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_string_format(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(self.s.fresh(), Ty::con(STRING));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| self.is_regex_path(&path[..end]))
            && self.path_type(&path[..end]).is_none()
            && !self.locals.iter().rev().any(|(n, _)| n == &path[0])
        {
            let after = taken[end - 1];
            let t = Ty::arrow(self.s.fresh(), Ty::con(REGEX));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if is_system_string_ctor(&path)
            && self.path_type(&path).is_none()
            && !self.locals.iter().rev().any(|(n, _)| n == &path[0])
            && let Some(call) = postfixes.get(taken[path.len() - 1])
            && call.has_token("(")
        {
            let after = taken[path.len() - 1];
            let t = Ty::arrow(self.s.fresh(), Ty::con(STRING));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_string_builder(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(self.s.fresh(), Ty::con(STRING_BUILDER));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_string_reader(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(Ty::con(STRING), Ty::con(TEXT_READER));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_char_get_unicode_category(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(Ty::con(CHAR), Ty::con(UNICODE_CATEGORY));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_string_is_null_or_empty(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(Ty::con(STRING), Ty::con(BOOL));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_hash_set(&path[..end]))
            && self.path_type(&path[..end]).is_none()
            && !self.locals.iter().rev().any(|(n, _)| n == &path[0])
        {
            let after = taken[end - 1];
            let place = span_to(after);
            if let Some(call) = postfixes.get(after)
                && call.has_token("(")
            {
                let elem_ty = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                    .map(|ba| self.expr(ba, Expected::Nothing))
                    .and_then(|arg_ty| self.collection_elem_ty(&arg_ty))
                    .unwrap_or_else(|| self.s.fresh());
                let t = of(HASH_SET, elem_ty);
                self.table.record(place, t.clone());
                return (t, &postfixes[after + 1..], None);
            }
            let t = Ty::arrow(self.s.fresh(), of(HASH_SET, self.s.fresh()));
            self.table.record(place, t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_resize_array(&path[..end]))
            && self.path_type(&path[..end]).is_none()
            && !self.locals.iter().rev().any(|(n, _)| n == &path[0])
        {
            let after = taken[end - 1];
            let place = span_to(after);
            if let Some(call) = postfixes.get(after)
                && call.has_token("(")
            {
                let elem_ty = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                    .map(|ba| self.expr(ba, Expected::Nothing))
                    .and_then(|arg_ty| self.collection_elem_ty(&arg_ty))
                    .unwrap_or_else(|| self.s.fresh());
                let t = of(RESIZE_ARRAY, elem_ty);
                self.table.record(place, t.clone());
                return (t, &postfixes[after + 1..], None);
            }
            let t = Ty::arrow(self.s.fresh(), of(RESIZE_ARRAY, self.s.fresh()));
            self.table.record(place, t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_dictionary(&path[..end]))
            && self.path_type(&path[..end]).is_none()
            && !self.locals.iter().rev().any(|(n, _)| n == &path[0])
        {
            let after = taken[end - 1];
            let place = span_to(after);
            let t = Ty::apps(Ty::con(DICTIONARY), vec![self.s.fresh(), self.s.fresh()]);
            if let Some(call) = postfixes.get(after)
                && call.has_token("(")
            {
                if let Some(ba) = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                {
                    self.expr(ba, Expected::Nothing);
                }
                self.table.record(place, t.clone());
                return (t, &postfixes[after + 1..], None);
            }
            let fn_t = Ty::arrow(self.s.fresh(), t);
            self.table.record(place, fn_t.clone());
            return (fn_t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_object_reference_equals(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(tuple(vec![self.s.fresh(), self.s.fresh()]), Ty::con(BOOL));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_string_equals(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let top = postfixes.get(after).and_then(|call| {
                call.has_token("(")
                    .then(|| call.child_rule("ParenBody")?.child_rule("BlockAt"))
                    .flatten()
                    .map(core_of)
            });
            let arg = match top {
                Some(t) if t.kind == "TupleExpr" && t.child_rules("RangeExpr").len() == 3 => {
                    tuple(vec![
                        Ty::con(STRING),
                        Ty::con(STRING),
                        Ty::con(STRING_COMPARISON),
                    ])
                }
                Some(t) if t.kind == "TupleExpr" && t.child_rules("RangeExpr").len() == 2 => {
                    tuple(vec![Ty::con(STRING), Ty::con(STRING)])
                }
                _ => self.s.fresh(),
            };
            let t = Ty::arrow(arg, Ty::con(BOOL));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| is_invariant_culture(&path[..end]))
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::con(CULTURE_INFO);
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) =
            (1..=path.len()).find(|&end| self.builtin_enum_member(&path[..end]).is_some())
            && self.path_type(&path[..end]).is_none()
            && let Some((ty, _)) = self.builtin_enum_member(&path[..end])
        {
            let after = taken[end - 1];
            let t = Ty::con(ty);
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| char_change_case(&path[..end]).is_some())
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(Ty::con(CHAR), Ty::con(CHAR));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| double_predicate(&path[..end]).is_some())
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(Ty::con(FLOAT), Ty::con(BOOL));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| char_predicate(&path[..end]).is_some())
            && self.path_type(&path[..end]).is_none()
        {
            let after = taken[end - 1];
            let t = Ty::arrow(Ty::con(CHAR), Ty::con(BOOL));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| numeric_bound_value(&path[..end]).is_some())
            && self.path_type(&path[..end]).is_none()
            && let Some((ty, _)) = numeric_bound_value(&path[..end])
        {
            let after = taken[end - 1];
            let t = Ty::con(ty);
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        if let Some(end) = (1..=path.len()).find(|&end| try_parse_target(&path[..end]).is_some())
            && self.path_type(&path[..end]).is_none()
            && let Some(target) = try_parse_target(&path[..end])
        {
            let after = taken[end - 1];
            let top = postfixes.get(after).and_then(|call| {
                call.has_token("(")
                    .then(|| call.child_rule("ParenBody")?.child_rule("BlockAt"))
                    .flatten()
                    .map(core_of)
            });
            let arg = match top {
                Some(t) if t.kind == "TupleExpr" && t.child_rules("RangeExpr").len() == 3 => {
                    tuple(vec![
                        Ty::con(STRING),
                        Ty::con(NUMBER_STYLES),
                        self.s.fresh(),
                    ])
                }
                _ => Ty::con(STRING),
            };
            let t = Ty::arrow(arg, tuple(vec![Ty::con(BOOL), Ty::con(target)]));
            self.table.record(span_to(after), t.clone());
            return (t, &postfixes[after..], None);
        }
        // `string(x)` and `sprintf("%d")(x)`
        let after = *taken.last().unwrap_or(&0);
        if let Some(call) = postfixes.get(after)
            && call.has_token("(")
            && let Some(arg) = call
                .child_rule("ParenBody")
                .and_then(|b| b.child_rule("BlockAt"))
            && let Some(t) = self.builtin_call(n, &path, &[arg], expected)
        {
            let place = (place_of(n).0, place_of(call).1);
            self.table.record(place, t.clone());
            return (t, &postfixes[after + 1..], None);
        }
        for k in (1..=path.len()).rev() {
            let end = taken[k - 1];
            let list = |p: &'n CstNode| p.child_rule("TypeArgsAdj");
            let own = end.checked_sub(1).and_then(|i| postfixes.get(i));
            let own = own.and_then(|p| list(p.child_rule("DotTarget")?));
            let args = own.or_else(|| postfixes.get(end).and_then(|p| list(p)));
            if let Some(t) = self.path_type_with(&path[..k], args.map(|args| (n, args))) {
                if t == Ty::Undetermined {
                    self.undetermined(core, format!("the type of `{}`", path[..k].join(".")));
                }
                let place = match end {
                    0 => place_of(core),
                    _ => (place_of(n).0, place_of(postfixes[end - 1]).1),
                };
                self.table.record(place, t.clone());
                let specs = self
                    .names
                    .resolve_name(&path[..k])
                    .and_then(|r| self.param_specs(r.symbol()).map(<[ParamSpec]>::to_vec));
                return (t, &postfixes[end..], specs);
            }
        }
        let t = self.undetermined(core, format!("the name `{}`", path.join(".")));
        (t, &postfixes[after..], None)
    }

    fn postfix(&mut self, p: &CstNode, receiver: &Ty, expected: Expected) -> Ty {
        if p.child_rule("TypeArgsAdj").is_some() {
            return receiver.clone();
        }
        if let Some(target) = p.child_rule("DotTarget") {
            let name = dot_target_name(target);
            if let Some(args) = target.child_rule("TypeArgsAdj") {
                let t = self.s.shallow(receiver);
                if let Some(t) = self.member_type_with(&t, &name, Some((p, args))) {
                    return t;
                }
            }
            return self.field(p, receiver, &name);
        }
        if let Some(index) = p.child_rule("IndexArgs") {
            let elems = index.child_rules("IndexElem");
            let mut indexes = Vec::new();
            let mut slice = elems.len() != 1;
            for e in elems {
                slice |= e.has_token("..") || e.has_token("*");
                for r in e
                    .child_rules("RangeExpr")
                    .into_iter()
                    .chain(e.child_rules("OrExpr"))
                {
                    slice |= r.has_token("..");
                    indexes.push(self.expr(r, Expected::Nothing));
                }
            }
            let t = self.s.shallow(receiver);
            let index = match indexes.as_slice() {
                [index] => index.clone(),
                _ => tuple(indexes),
            };
            if let Some(cands) = self.member_overloads(&t, "Item") {
                return self.choose_overload(p, &cands, &index).1;
            }
            if let Some(item) = self.member_type(&t, "Item") {
                return self.apply_type(p, &item, &[index]);
            }
            if slice {
                return t;
            }
            if let Some((k, v)) = dictionary_args(&t) {
                self.same(p, &index, k);
                return v.clone();
            }
            return match tuple_or_map(&t) {
                Some(value) => value,
                None => self.item_of(p, &t),
            };
        }
        if p.has_token("(") {
            return match p
                .child_rule("ParenBody")
                .and_then(|b| b.child_rule("BlockAt"))
            {
                Some(arg) => self.apply(p, receiver, &[arg], expected),
                None => self.apply_type(p, receiver, &[Ty::con(UNIT)]),
            };
        }
        self.undetermined(p, "a dynamic member".to_owned())
    }

    /// The type of the member `name` that the declaration of `t` gives.
    pub(super) fn member_type(&mut self, t: &Ty, name: &str) -> Option<Ty> {
        self.member_type_with(t, name, None)
    }

    /// Like [`Infer::member_type`], for the expression and the type arguments of the member.
    fn member_type_with(
        &mut self,
        t: &Ty,
        name: &str,
        type_args: Option<(&CstNode, &CstNode)>,
    ) -> Option<Ty> {
        self.inherited_member_type(t, name, type_args, &mut BTreeSet::new())
            .or_else(|| {
                let (k, v) = two_arguments_of(t, DICTIONARY)?;
                let iface = Ty::apps(Ty::con(IDICTIONARY), vec![k.clone(), v.clone()]);
                self.inherited_member_type(&iface, name, type_args, &mut BTreeSet::new())
            })
    }

    fn inherited_member_type(
        &mut self,
        t: &Ty,
        name: &str,
        type_args: Option<(&CstNode, &CstNode)>,
        visited: &mut BTreeSet<String>,
    ) -> Option<Ty> {
        let (head, args) = t.spine();
        let Ty::Con(con) = head else {
            return None;
        };
        if !visited.insert(con.clone()) {
            return None;
        }
        let def = self.type_def(con)?;
        let params: BTreeMap<String, Ty> = def
            .params
            .iter()
            .cloned()
            .zip(args.into_iter().cloned())
            .collect();
        let field = match &def.kind {
            Kind::Record(fields) => fields.iter().find(|(f, _)| f == name).map(|(_, t)| t),
            _ => None,
        };
        let scheme = match field {
            Some(t) => Scheme::mono(t.clone()),
            None => match def.members.get(name) {
                Some(s) => s.clone(),
                None => {
                    let bases = def
                        .bases
                        .iter()
                        .map(|base| base.subst_vars(&params))
                        .collect::<Vec<_>>();
                    return bases.iter().find_map(|base| {
                        self.inherited_member_type(base, name, type_args, visited)
                    });
                }
            },
        };
        let written = def.written.get(name).cloned().unwrap_or_default();
        let scheme = Scheme {
            vars: scheme
                .vars
                .into_iter()
                .filter(|v| !params.contains_key(v))
                .collect(),
            ty: scheme.ty.subst_vars(&params),
        };
        let written: Vec<Ty> = written.iter().map(|t| t.subst_vars(&params)).collect();
        Some(self.instantiate(name, &scheme, &written, type_args))
    }

    pub(super) fn member(&mut self, node: &CstNode, t: &Ty, name: &str) -> Ty {
        let t = self.s.shallow(t);
        if t == Ty::Undetermined {
            return t;
        }
        if let Some(m) = self.member_type(&t, name) {
            return m;
        }
        let collection = [LIST, ARRAY, "Set"].iter().find_map(|c| argument_of(&t, c));
        let option = [OPTION, VALUE_OPTION, REF, LAZY]
            .iter()
            .find_map(|c| argument_of(&t, c));
        match (name, collection, option) {
            ("Length" | "Count", Some(_), _) => Ty::con(INT),
            ("Length", ..) if t == Ty::con(STRING) => Ty::con(INT),
            ("ToLowerInvariant" | "ToUpperInvariant", ..) if t == Ty::con(STRING) => {
                Ty::arrow(Ty::con(UNIT), Ty::con(STRING))
            }
            ("Equals", ..) if t == Ty::con(STRING) => Ty::arrow(self.s.fresh(), Ty::con(BOOL)),
            ("StartsWith" | "EndsWith", ..) if t == Ty::con(STRING) => {
                Ty::arrow(Ty::con(STRING), Ty::con(BOOL))
            }
            ("Split", ..) if t == Ty::con(STRING) => {
                Ty::arrow(self.s.fresh(), of(ARRAY, Ty::con(STRING)))
            }
            ("Length", ..) if t == Ty::con(STRING_BUILDER) => Ty::con(INT),
            ("Clear", ..) if t == Ty::con(STRING_BUILDER) => {
                Ty::arrow(Ty::con(UNIT), Ty::con(STRING_BUILDER))
            }
            ("Append" | "AppendLine" | "AppendFormat", ..) if t == Ty::con(STRING_BUILDER) => {
                Ty::arrow(self.s.fresh(), Ty::con(STRING_BUILDER))
            }
            ("Remove", ..) if t == Ty::con(STRING_BUILDER) => Ty::arrow(
                tuple(vec![Ty::con(INT), Ty::con(INT)]),
                Ty::con(STRING_BUILDER),
            ),
            ("Peek" | "Read", ..) if t == Ty::con(TEXT_READER) => {
                Ty::arrow(Ty::con(UNIT), Ty::con(INT))
            }
            (
                "Name"
                | "DisplayName"
                | "EnglishName"
                | "NativeName"
                | "TwoLetterISOLanguageName"
                | "ThreeLetterISOLanguageName",
                ..,
            ) if t == Ty::con(CULTURE_INFO) => Ty::con(STRING),
            ("LCID", ..) if t == Ty::con(CULTURE_INFO) => Ty::con(INT),
            ("IsReadOnly", ..) if t == Ty::con(CULTURE_INFO) => Ty::con(BOOL),
            ("Count", ..) if argument_of(&t, HASH_SET).is_some() => Ty::con(INT),
            ("Add" | "Contains" | "Remove", ..) if argument_of(&t, HASH_SET).is_some() => {
                let item = argument_of(&t, HASH_SET).unwrap().clone();
                Ty::arrow(item, Ty::con(BOOL))
            }
            ("Clear", ..) if argument_of(&t, HASH_SET).is_some() => {
                Ty::arrow(Ty::con(UNIT), Ty::con(UNIT))
            }
            ("Count", ..) if argument_of(&t, RESIZE_ARRAY).is_some() => Ty::con(INT),
            ("Add", ..) if argument_of(&t, RESIZE_ARRAY).is_some() => {
                let item = argument_of(&t, RESIZE_ARRAY).unwrap().clone();
                Ty::arrow(item, Ty::con(UNIT))
            }
            ("Clear", ..) if argument_of(&t, RESIZE_ARRAY).is_some() => {
                Ty::arrow(Ty::con(UNIT), Ty::con(UNIT))
            }
            ("ToArray", ..) if argument_of(&t, RESIZE_ARRAY).is_some() => {
                let item = argument_of(&t, RESIZE_ARRAY).unwrap().clone();
                Ty::arrow(Ty::con(UNIT), of(ARRAY, item))
            }
            ("Item", ..) if argument_of(&t, RESIZE_ARRAY).is_some() => {
                argument_of(&t, RESIZE_ARRAY).unwrap().clone()
            }
            ("Count", ..) if dictionary_args(&t).is_some() => Ty::con(INT),
            ("TryGetValue", ..) if dictionary_args(&t).is_some() => {
                let (k, v) = dictionary_args(&t).unwrap();
                Ty::arrow(k.clone(), tuple(vec![Ty::con(BOOL), v.clone()]))
            }
            ("Add", ..) if dictionary_args(&t).is_some() => {
                let (k, v) = dictionary_args(&t).unwrap();
                Ty::arrow(tuple(vec![k.clone(), v.clone()]), Ty::con(UNIT))
            }
            ("ContainsKey" | "Remove", ..) if dictionary_args(&t).is_some() => {
                let (k, _) = dictionary_args(&t).unwrap();
                Ty::arrow(k.clone(), Ty::con(BOOL))
            }
            ("Clear", ..) if dictionary_args(&t).is_some() => {
                Ty::arrow(Ty::con(UNIT), Ty::con(UNIT))
            }
            ("Item", ..) if dictionary_args(&t).is_some() => dictionary_args(&t).unwrap().1.clone(),
            ("GetEnumerator", ..)
                if [SEQ, LIST, ARRAY, "Set", HASH_SET, RESIZE_ARRAY]
                    .iter()
                    .any(|c| argument_of(&t, c).is_some()) =>
            {
                let item = [SEQ, LIST, ARRAY, "Set", HASH_SET, RESIZE_ARRAY]
                    .iter()
                    .find_map(|c| argument_of(&t, c))
                    .unwrap()
                    .clone();
                Ty::arrow(Ty::con(UNIT), of(ENUMERATOR, item))
            }
            ("HasFlag", ..) if self.is_enum_ty(&t) => Ty::arrow(t.clone(), Ty::con(BOOL)),
            ("IsMatch", ..) if t == Ty::con(REGEX) => Ty::arrow(Ty::con(STRING), Ty::con(BOOL)),
            ("Match", ..) if t == Ty::con(REGEX) => {
                Ty::arrow(Ty::con(STRING), Ty::con(REGEX_MATCH))
            }
            ("Replace", ..) if t == Ty::con(REGEX) => Ty::arrow(
                tuple(vec![Ty::con(STRING), Ty::con(STRING)]),
                Ty::con(STRING),
            ),
            ("Success", ..) if t == Ty::con(REGEX_MATCH) => Ty::con(BOOL),
            ("Index" | "Length", ..) if t == Ty::con(REGEX_MATCH) => Ty::con(INT),
            ("Value", ..) if t == Ty::con(REGEX_MATCH) => Ty::con(STRING),
            ("Head", Some(item), _) => item.clone(),
            ("Tail", Some(_), _) => t.clone(),
            ("IsEmpty", Some(_), _) | ("IsSome" | "IsNone", _, Some(_)) => Ty::con(BOOL),
            ("Value" | "contents", _, Some(item)) => item.clone(),
            ("Force", _, Some(item)) if t.head_con() == Some(LAZY) => {
                Ty::arrow(Ty::con(UNIT), item.clone())
            }
            ("IsValueCreated", ..) if t.head_con() == Some(LAZY) => Ty::con(BOOL),
            ("Message", ..) if t == Ty::con(EXN) => Ty::con(STRING),
            ("ToString", ..) => Ty::arrow(Ty::con(UNIT), Ty::con(STRING)),
            _ if self.is_unsolved(&t) => self.undetermined(
                node,
                format!("the member `{name}` of a value without a type"),
            ),
            _ => {
                let owner = t.head_con().unwrap_or("a function").to_owned();
                self.undetermined(node, format!("the member `{name}` of `{owner}`"))
            }
        }
    }

    fn is_enum_ty(&self, t: &Ty) -> bool {
        let Some(con) = t.head_con() else {
            return false;
        };
        matches!(
            con,
            STRING_COMPARISON
                | STRING_SPLIT_OPTIONS
                | REGEX_OPTIONS
                | NUMBER_STYLES
                | UNICODE_CATEGORY
        ) || self
            .type_def(con)
            .is_some_and(|d| matches!(d.kind, Kind::Enum))
    }

    /// Element type of a collection argument passed to `HashSet(...)`.
    fn collection_elem_ty(&mut self, ty: &Ty) -> Option<Ty> {
        let ty = self.s.shallow(ty);
        [ARRAY, LIST, SEQ, "Set", HASH_SET, RESIZE_ARRAY]
            .iter()
            .find_map(|con| argument_of(&ty, con).cloned())
    }

    /// The type of the last declared record that has all the fields `names`.
    pub(super) fn record_with(&mut self, names: &[&str]) -> Option<Ty> {
        let ctor = self
            .names
            .records
            .iter()
            .rev()
            .filter(|r| r.start < self.names.here)
            .find(|r| names.iter().all(|n| r.fields.iter().any(|f| f == n)))
            .map(|r| r.name.clone())?;
        let path = self.find_type(&[ctor])?;
        self.applied(&path)
    }

    /// The type of the record of another file that has exactly the fields `names`.
    fn foreign_record(&mut self, qualifier: &[String], names: &[&str]) -> Option<Ty> {
        let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        let (module, record) = self
            .names
            .foreign_record(qualifier, &names.iter().collect())?;
        self.applied(&module.child(&record.name).dotted())
    }

    /// The declared type `path`, with new types for its parameters.
    fn applied(&mut self, path: &str) -> Option<Ty> {
        let params = self.type_def(path)?.params.len();
        let args = (0..params).map(|_| self.s.fresh()).collect();
        let con = if path == REF_TYPE { REF } else { path };
        Some(Ty::apps(Ty::con(con), args))
    }

    // Atoms ---------------------------------------------------------------------------

    fn atom(&mut self, n: &CstNode, expected: Expected) -> Ty {
        if is_array_form(n) || is_list_form(n) {
            return self.collection(n, expected);
        }
        if let Some(body) = n.child_rule("ParenBody") {
            return match body.child_rule("BlockAt") {
                Some(b) => self.tail(b, expected),
                None => Ty::con(UNIT),
            };
        }
        if n.has_token("begin") {
            return n
                .child_rule("BlockAt")
                .map_or(Ty::con(UNIT), |b| self.tail(b, expected));
        }
        if let Some(op) = n.child_rule("OpName") {
            return self.operator_function(n, op.collect_text().trim());
        }
        if n.has_token("(*)") {
            return self.operator_function(n, "*");
        }
        if let Some(body) = n.child_rule("BraceBody") {
            return self.braces(n, body, expected);
        }
        if let Some(c) = n.child_rule("Const") {
            for hole in c.find_all("HoleBody") {
                if let Some(b) = hole.child_rule("BlockAt") {
                    let t = self.expr(b, Expected::Nothing);
                    self.choose_by(hole, "an interpolated string", &t);
                }
            }
            let text = c.collect_text();
            return if text.trim() == "null" {
                self.s.fresh()
            } else {
                constant(&text)
            };
        }
        if let Some(k) = n.child_rule("KeywordAtom") {
            return match k.collect_text().trim() {
                "true" | "false" => Ty::con(BOOL),
                "null" => self.s.fresh(),
                word => self.undetermined(n, format!("`{word}`")),
            };
        }
        if let Some(name) = atomic_base_ident(n) {
            if let Some(scheme) = self.local(&name).cloned() {
                let t = scheme.instantiate(&mut self.s);
                if t == Ty::Undetermined {
                    self.undetermined(n, format!("the variable `{name}`"));
                }
                return t;
            }
            return match self.path_type(std::slice::from_ref(&name)) {
                Some(Ty::Undetermined) => self.undetermined(n, format!("the type of `{name}`")),
                Some(t) => t,
                None => self.undetermined(n, format!("the name `{name}`")),
            };
        }
        if n.child_rule("ConstraintTypars").is_some() {
            let member = n
                .child_rule("IdentOrOp")
                .map(|m| m.collect_text().trim().to_owned())
                .unwrap_or_default();
            let is_static = n
                .children
                .iter()
                .take_while(|c| c.kind != "IdentOrOp")
                .any(|c| {
                    c.collect_text()
                        .split_whitespace()
                        .any(|w| w.trim_start_matches('(') == "static")
                });
            if is_static
                && member == "TryParse"
                && let Some(arg_expr) = n.child_rule("TypedExpr")
                && let Some((str_node, out_node)) = super::syntax::unwrap_srtp_tuple_pair(arg_expr)
            {
                self.want(str_node, &Ty::con(STRING));
                let out_ty = if let Some(ct) = n.child_rule("ConstraintTypars")
                    && let Some(tp) = ct.child_rule("Typar")
                {
                    self.type_variable(tp.collect_text().trim())
                } else {
                    self.s.fresh()
                };
                if let Some(name) = out_node
                    .collect_text()
                    .trim()
                    .strip_prefix('&')
                    .map(str::trim)
                    && let Some(scheme) = self.local(name).cloned()
                {
                    let var_ty = scheme.instantiate(&mut self.s);
                    self.same(out_node, &var_ty, &out_ty);
                } else {
                    self.expr(out_node, Expected::Nothing);
                }
                self.table.record(place_of(out_node), out_ty.clone());
                self.table.record(place_of(n), out_ty);
                return Ty::con(BOOL);
            }
            return self.s.fresh();
        }
        if is_unit_form(n) {
            return Ty::con(UNIT);
        }
        self.undetermined(n, "a form of an atom".to_owned())
    }

    /// The type of an operator in parentheses.
    fn operator_function(&mut self, n: &CstNode, op: &str) -> Ty {
        let name = format!("({op})");
        if let Some(t) = self.operator_definition(&name) {
            return t;
        }
        let binary = |t: Ty, r: Ty| Ty::arrows(vec![t.clone(), t], r);
        match op {
            "+" | "-" | "*" | "/" | "%" => {
                let t = self.number(INT);
                binary(t.clone(), t)
            }
            "=" | "<>" | "<" | "<=" | ">" | ">=" => binary(self.s.fresh(), Ty::con(BOOL)),
            "&&" | "||" => binary(Ty::con(BOOL), Ty::con(BOOL)),
            "~-" | "~+" | "~~~" => {
                let t = self.number(INT);
                Ty::arrow(t.clone(), t)
            }
            "&&&" | "|||" | "^^^" => {
                let t = self.number(INT);
                binary(t.clone(), t)
            }
            "<<<" | ">>>" => {
                let t = self.number(INT);
                Ty::arrows(vec![t.clone(), Ty::con(INT)], t)
            }
            "**" => {
                let t = self.number(FLOAT);
                binary(t.clone(), t)
            }
            "@" => {
                let list = of(LIST, self.s.fresh());
                binary(list.clone(), list)
            }
            "::" => {
                let item = self.s.fresh();
                let list = of(LIST, item.clone());
                Ty::arrow(tuple(vec![item, list.clone()]), list)
            }
            // The pipes and the compositions, which the library defines
            _ => match self.path_type(&[name]) {
                Some(t) => t,
                None => self.unknown_operator(n, op),
            },
        }
    }

    fn collection(&mut self, n: &CstNode, expected: Expected) -> Ty {
        let con = if is_array_form(n) { ARRAY } else { LIST };
        let item = self.s.fresh();
        let ty = of(con, item.clone());
        self.hint_result(&ty, expected);
        self.want_arguments(&ty, expected);
        let items = n.child_rule("BlockAt");
        if let Some(b) = items.filter(|b| has_only_elements(b)) {
            for e in b.child_rules("SeqItem") {
                if let Some(e) = e.child_rule("TypedExpr") {
                    self.element(e, &item);
                }
            }
        } else if let Some(b) = items {
            let sink = Sink::Items {
                item,
                implicit: !yields(b),
            };
            self.comprehension(&b.child_rules("SeqItem"), &sink);
        }
        ty
    }

    /// An element of a list or an array whose elements have the type `item`. When only one of the
    /// two is `unit`, the element keeps its own type, and the lowering reports it.
    fn element(&mut self, e: &CstNode, item: &Ty) {
        let core = core_of(e);
        let is_first = self.is_unsolved(item);
        let expected = if is_first {
            Expected::Nothing
        } else {
            Expected::Want(item)
        };
        let mut ty = self.core(core, expected);
        let (own, wanted) = (self.s.shallow(&ty), self.s.shallow(item));
        let is_known = |t: &Ty| !matches!(t, Ty::Meta(_) | Ty::Undetermined);
        let is_other = is_known(&own)
            && is_known(&wanted)
            && (own == Ty::con(UNIT)) != (wanted == Ty::con(UNIT))
            && !self.accepts_subtypes(&wanted);
        if is_first {
            self.same(e, item, &ty);
        } else if !is_other {
            ty = self.convert(core, item, &ty);
        }
        self.record(e, &ty);
    }

    fn braces(&mut self, n: &CstNode, body: &CstNode, expected: Expected) -> Ty {
        if let Some(o) = body.child_rule("ObjectExpr") {
            return self.object(o);
        }
        if let Some(fields) = body.child_rule("RecordExprFieldsAt") {
            return self.record_expr(n, body, fields, expected);
        }
        if let Some(b) = body.child_rule("BlockAt") {
            self.expr(b, Expected::Nothing);
        }
        self.undetermined(n, "an expression in braces".to_owned())
    }

    fn record_expr(
        &mut self,
        n: &CstNode,
        body: &CstNode,
        fields: &CstNode,
        expected: Expected,
    ) -> Ty {
        let copied = body
            .child_rule("AppExpr")
            .map(|e| self.expr(e, Expected::Nothing));
        let of_copied = copied.as_ref().map(|t| self.s.shallow(t));
        let known = of_copied.and_then(|t| match &self.type_def(t.head_con()?)?.kind {
            Kind::Record(fields) => Some(fields.clone()),
            _ => None,
        });
        // `{ r with A.B = 1 }` changes the field `B` of the field `A`.
        let values: Vec<(Vec<String>, &CstNode)> = fields
            .child_rules("RecordExprField")
            .into_iter()
            .filter_map(|f| {
                let mut path = split_path(&f.child_rule("LongIdent")?.collect_text());
                let nested = match copied {
                    Some(_) => self.names.field_path(known.as_deref(), &path),
                    None => None,
                };
                let path = nested.or_else(|| Some(vec![path.pop()?]))?;
                Some((path, f.child_rule("ValueAt")?))
            })
            .collect();
        let context = match expected {
            Expected::Hint(e) | Expected::Want(e) => Some(self.s.shallow(e)),
            Expected::Nothing => None,
        };
        let names: Vec<&str> = values.iter().map(|(f, _)| f[0].as_str()).collect();
        // `M`, `T` or `M.T` of a field that is written `M.T.Name`
        let qualifier = fields
            .child_rules("RecordExprField")
            .into_iter()
            .filter_map(|f| {
                let mut path = split_path(&f.child_rule("LongIdent")?.collect_text());
                path.pop();
                Some(path)
            })
            .rfind(|path| !path.is_empty())
            .unwrap_or_default();
        let is_record = |s: &Self, t: &Ty| {
            t.head_con()
                .and_then(|c| s.type_def(c))
                .is_some_and(|d| matches!(d.kind, Kind::Record(_)))
        };
        let ty = match copied.iter().cloned().chain(context).find(|t| {
            let t = self.s.shallow(t);
            is_record(self, &t)
        }) {
            Some(t) => t,
            None => match self.record_with(&names) {
                Some(t) => t,
                None if copied.is_none()
                    && let Some(t) = self.foreign_record(&qualifier, &names) =>
                {
                    t
                }
                None => self.undetermined(n, "a record without a declaration".to_owned()),
            },
        };
        for (path, value) in values {
            let t = path
                .iter()
                .fold(ty.clone(), |t, name| self.member(value, &t, name));
            self.first_want(value, &t);
        }
        ty
    }

    /// `{ new I with ... }`: the members have the types that the interface gives.
    fn object(&mut self, o: &CstNode) -> Ty {
        let ty = o
            .child_rule("AppType")
            .map_or(Ty::Undetermined, |t| self.annotation(t));
        if let Some(arg) = o.child_rule("Atomic") {
            self.expr(arg, Expected::Nothing);
        }
        if let Some(members) = o.child_rule("MembersAt") {
            self.implementations(members, &ty, &ty);
        }
        for i in o.child_rules("InterfaceImpl") {
            let t = i
                .child_rule("AppType")
                .map_or(Ty::Undetermined, |t| self.annotation(t));
            if let Some(members) = i.child_rule("MembersAt") {
                self.implementations(members, &t, &ty);
            }
        }
        ty
    }

    // Comprehensions and computation expressions --------------------------------------

    /// `builder { ... }`: the type that the members of the builder give (`seq` makes a
    /// sequence of its items).
    fn computation(&mut self, head: &CstNode, body: &CstNode) -> Ty {
        let mut builder = self.expr(head, Expected::Nothing);
        // `seq` is a function too.
        if head.collect_text().trim() == "seq" && matches!(builder, Ty::Pi { .. }) {
            builder = Ty::con(SEQ_BUILDER);
            self.record(head, &builder);
        }
        let items = body
            .child_rule("BlockAt")
            .map(|b| b.child_rules("SeqItem"))
            .unwrap_or_default();
        let is_seq = matches!(self.s.shallow(&builder), Ty::Con(c) if c == SEQ_BUILDER);
        if is_seq {
            let item = self.s.fresh();
            let sink = Sink::Items {
                item: item.clone(),
                implicit: !items.iter().any(|i| yields(i)),
            };
            self.comprehension(&items, &sink);
            return of(SEQ, item);
        }
        let mut t = self.comprehension(&items, &Sink::Builder(builder.clone()));
        if let Some(delay) = self.member_type(&builder, "Delay") {
            t = self.apply_type(body, &delay, &[Ty::arrow(Ty::con(UNIT), t)]);
        }
        if let Some(run) = self.member_type(&builder, "Run") {
            t = self.apply_type(body, &run, &[t]);
        }
        t
    }

    /// The type of a call of a member of a builder.
    fn builder_call(&mut self, node: &CstNode, sink: &Sink, member: &str, args: Vec<Ty>) -> Ty {
        let Sink::Builder(b) = sink else {
            return Ty::con(UNIT);
        };
        let b = self.s.shallow(b);
        match self.member_type(&b, member) {
            Some(f) => {
                let arg = match args.len() {
                    0 => Ty::con(UNIT),
                    1 => args.into_iter().next().unwrap_or(Ty::Undetermined),
                    _ => tuple(args),
                };
                self.apply_type(node, &f, &[arg])
            }
            None => Ty::Undetermined,
        }
    }

    /// The type of the items of a comprehension, for a builder; the items of a list go to
    /// `sink`.
    fn comprehension(&mut self, items: &[&CstNode], sink: &Sink) -> Ty {
        let mark = self.locals.len();
        let t = self.comprehension_items(items, sink);
        self.locals.truncate(mark);
        t
    }

    fn comprehension_items(&mut self, items: &[&CstNode], sink: &Sink) -> Ty {
        let Some((item, rest)) = items.split_first() else {
            return self.zero(sink);
        };
        if let Some(la) = item.child_rule("LetAt") {
            let bang = la
                .child_rule("LetKw")
                .is_some_and(|k| k.collect_text().contains('!'));
            if bang {
                return self.bang_bindings(la, item, rest, sink);
            }
            self.let_at(la);
            return match item.child_rule("BlockAt") {
                Some(b) => self.comprehension_items(&b.child_rules("SeqItem"), sink),
                None => self.comprehension_items(rest, sink),
            };
        }
        if item.has_token("do!") {
            let t = item
                .child_rule("BlockAt")
                .map_or(Ty::Undetermined, |b| self.expr(b, Expected::Nothing));
            let next = self.comprehension_items(rest, sink);
            return self.builder_call(item, sink, "Bind", vec![t, Ty::arrow(Ty::con(UNIT), next)]);
        }
        let first = if let Some(k) = item.child_rule("YieldKw") {
            let keyword = k.collect_text().trim().to_owned();
            item.child_rule("TypedExpr")
                .map_or(Ty::Undetermined, |e| self.yielded(item, &keyword, e, sink))
        } else if let Some(e) = item.child_rule("TypedExpr").filter(|_| is_plain(item)) {
            self.comprehension_expr(e, sink)
        } else if let Some(b) = item.child_rule("BlockAt") {
            self.expr(b, Expected::Nothing);
            return self.comprehension_items(rest, sink);
        } else {
            self.builder_call(item, sink, "Return", vec![Ty::con(UNIT)])
        };
        if rest.is_empty() {
            return first;
        }
        let next = self.comprehension_items(rest, sink);
        if next == Ty::Undetermined {
            first
        } else {
            next
        }
    }

    fn zero(&mut self, sink: &Sink) -> Ty {
        match sink {
            Sink::Items { .. } => Ty::con(UNIT),
            Sink::Builder(b) => {
                let b = self.s.shallow(b);
                match self.member_type(&b, "Zero").map(|f| self.s.shallow(&f)) {
                    Some(Ty::Pi { cod, .. }) => *cod,
                    _ => Ty::Undetermined,
                }
            }
        }
    }

    fn yielded(&mut self, node: &CstNode, keyword: &str, e: &CstNode, sink: &Sink) -> Ty {
        match (sink, keyword) {
            (Sink::Items { item, .. }, "yield" | "return" | "->") => {
                self.first_want(e, &item.clone());
                Ty::con(UNIT)
            }
            (Sink::Items { item, .. }, _) => {
                let t = self.expr(e, Expected::Nothing);
                let t = self.item_of(e, &t);
                self.same(e, &item.clone(), &t);
                Ty::con(UNIT)
            }
            (Sink::Builder(_), _) => {
                let member = match keyword {
                    "return" => "Return",
                    "return!" => "ReturnFrom",
                    "yield!" => "YieldFrom",
                    _ => "Yield",
                };
                let t = self.expr(e, Expected::Nothing);
                self.builder_call(node, sink, member, vec![t])
            }
        }
    }

    /// `let! p = e` and what follows: the function that `Bind` takes.
    fn bang_bindings(
        &mut self,
        la: &CstNode,
        item: &CstNode,
        rest: &[&CstNode],
        sink: &Sink,
    ) -> Ty {
        let mut result = None;
        for b in la.child_rules("Binding") {
            let value = b
                .child_rule("Block")
                .map_or(Ty::Undetermined, |b| self.expr(b, Expected::Nothing));
            let (bound, next) = (self.s.fresh(), self.s.fresh());
            let t = self.builder_call(
                b,
                sink,
                "Bind",
                vec![value, Ty::arrow(bound.clone(), next.clone())],
            );
            let bound = if t == Ty::Undetermined {
                Ty::Undetermined
            } else {
                bound
            };
            if let Some(p) = b.child_rule("HeadPattern") {
                self.pattern(p, &bound);
            }
            result = Some((t, next));
        }
        let body = match item.child_rule("BlockAt") {
            Some(b) => self.comprehension_items(&b.child_rules("SeqItem"), sink),
            None => self.comprehension_items(rest, sink),
        };
        match result {
            Some((t, next)) => {
                self.same(la, &next, &body);
                t
            }
            None => body,
        }
    }

    /// An expression among the items of a comprehension: the blocks inside `if`, `match`,
    /// `for` and the like are items, too.
    fn comprehension_expr(&mut self, e: &CstNode, sink: &Sink) -> Ty {
        let core = core_of(e);
        let nothing = Expected::Nothing;
        if core.kind != "KeywordExpr" {
            return self.plain_item(e, sink);
        }
        if let Some(i) = core.child_rule("IfExpr") {
            let elifs = i.child_rules("ElifBranch");
            let pairs = std::iter::once(i.child_rules("BlockAt"))
                .chain(elifs.iter().map(|b| b.child_rules("BlockAt")));
            let mut result = Ty::Undetermined;
            for pair in pairs {
                if let [c, body] = pair.as_slice() {
                    self.want(c, &Ty::con(BOOL));
                    let t = self.comprehension(&body.child_rules("SeqItem"), sink);
                    result = self.joined(core, result, t);
                }
            }
            if let Some(b) = i
                .child_rule("ElseBranch")
                .and_then(|b| b.child_rule("BlockAt"))
            {
                let t = self.comprehension(&b.child_rules("SeqItem"), sink);
                result = self.joined(core, result, t);
            }
            return result;
        }
        if let Some(m) = core.child_rule("MatchExpr") {
            let value = m
                .child_rule("BlockAt")
                .map_or(Ty::Undetermined, |b| self.expr(b, nothing));
            return m.child_rule("Clauses").map_or(Ty::Undetermined, |c| {
                self.comprehension_clauses(core, c, &value, sink, Ty::Undetermined)
            });
        }
        if let Some(t) = core.child_rule("TryExpr") {
            let blocks = t.child_rules("BlockAt");
            let result = blocks.first().map_or(Ty::Undetermined, |b| {
                self.comprehension(&b.child_rules("SeqItem"), sink)
            });
            if let Some(last) = blocks.get(1) {
                self.expr(last, nothing);
            }
            return match t.child_rule("Clauses") {
                Some(c) => {
                    self.handlers(c);
                    self.comprehension_clauses(core, c, &Ty::con(EXN), sink, result)
                }
                None => result,
            };
        }
        if let Some(f) = core.child_rule("ForExpr") {
            let mark = self.locals.len();
            let over = self.for_variable(f);
            let mut t = Ty::Undetermined;
            if let Some(fb) = f.child_rule("ForBody")
                && let Some(b) = fb.child_rule("BlockAt")
            {
                t = if fb.has_token("->") {
                    self.yielded(f, "->", b, sink)
                } else {
                    self.comprehension(&b.child_rules("SeqItem"), sink)
                };
            }
            self.locals.truncate(mark);
            let item = self.s.fresh();
            return self.builder_call(f, sink, "For", vec![over, Ty::arrow(item, t)]);
        }
        if core.has_token("while") {
            if let [c, body] = core.child_rules("BlockAt").as_slice() {
                self.want(c, &Ty::con(BOOL));
                self.comprehension(&body.child_rules("SeqItem"), sink);
            }
            return self.zero(sink);
        }
        self.plain_item(e, sink)
    }

    fn joined(&mut self, node: &CstNode, a: Ty, b: Ty) -> Ty {
        match (&a, &b) {
            (Ty::Undetermined, _) => b,
            (_, Ty::Undetermined) => a,
            _ => {
                self.same(node, &a, &b);
                a
            }
        }
    }

    fn comprehension_clauses(
        &mut self,
        node: &CstNode,
        clauses: &CstNode,
        value: &Ty,
        sink: &Sink,
        result: Ty,
    ) -> Ty {
        let mut result = result;
        self.each_clause(clauses, value, |s, body| {
            let t = s.comprehension(&body.child_rules("SeqItem"), sink);
            result = s.joined(node, result.clone(), t);
        });
        result
    }

    /// An expression among items without `yield`: a statement when its type is `unit`, whatever
    /// the type `item` of the items is, and an item otherwise.
    fn implicit_item(&mut self, e: &CstNode, item: &Ty) {
        let core = core_of(e);
        let is_first = self.is_unsolved(item);
        let expected = if is_first {
            Expected::Nothing
        } else {
            Expected::Want(item)
        };
        let mut ty = self.core(core, expected);
        if self.s.shallow(&ty) != Ty::con(UNIT) {
            if is_first {
                self.same(e, item, &ty);
            } else {
                ty = self.convert(core, item, &ty);
            }
        }
        self.record(e, &ty);
    }

    fn plain_item(&mut self, e: &CstNode, sink: &Sink) -> Ty {
        match sink {
            Sink::Items {
                item,
                implicit: true,
            } => {
                let item = item.clone();
                // `[a .. b]` has the items of the range.
                if core_of(e).kind == "RangeExpr" {
                    let t = self.expr(e, Expected::Nothing);
                    let t = self.item_of(e, &t);
                    self.same(e, &item, &t);
                } else {
                    self.implicit_item(e, &item);
                }
                Ty::con(UNIT)
            }
            Sink::Items { .. } => {
                self.expr(e, Expected::Nothing);
                Ty::con(UNIT)
            }
            Sink::Builder(_) => {
                self.expr(e, Expected::Nothing);
                self.zero(sink)
            }
        }
    }
}

/// The functions whose operation is chosen by the type of the first argument.
const CHOSEN_BY_ARGUMENT: [&str; 8] = [
    "string", "int", "float", "abs", "compare", "min", "max", "sign",
];

fn args_have_named_arg(args: &[&CstNode], specs: &[ParamSpec]) -> bool {
    args.iter().any(|a| {
        parse_named_arg(a)
            .is_some_and(|(name, is_opt_q, _)| is_opt_q || specs.iter().any(|s| s.name == name))
    })
}

/// The type of the values of a map.
fn tuple_or_map(t: &Ty) -> Option<Ty> {
    let (head, args) = t.spine();
    match args.as_slice() {
        [_, value] if *head == Ty::con("Map") => Some((*value).clone()),
        _ => None,
    }
}
