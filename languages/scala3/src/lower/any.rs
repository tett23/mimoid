//! The values of the types that do not tell the form of their values: `Any` and the unions
//! (ADR 0305, 4). Such a value is a pair of the value and its type, or `null`.

use super::choose::{Relation, concat};
use super::{LowerCtx, TypedExpr};

use crate::runtime::{is_null, string_equals};
use crate::typeck::infer::{EQUALS, UNBOX};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::ast_kit::Pat;
use mimoid_lang_common::infer::{Change, is_determined, place_of};
use mimoid_lang_common::ir::{
    app, bool_lit, call_closure, case_expr, ctor_hash, if_else, int, let_in, make_con, prim,
    simple_fn, str_lit, unsupported_text, var,
};
use mimoid_lang_common::names::symbol_name;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::BTreeSet;

/// A value with its type: the type and the value.
const BOX: &str = "_Any";
/// A type: the kind, the text of the type, the text of its arguments, the function for the text of
/// a value, and the function that compares two values.
const TYPE: &str = "_Type";
const TYPE_ARITY: usize = 5;

/// The kind of a value whose type the compiler did not find.
const UNKNOWN: i64 = 0;
/// The kind of `null`.
const NULL: i64 = -1;
/// The kind of an instance of a class or of a `case class`, which tells its class itself.
const CLASS: i64 = 1;
/// The kinds of the numeric types, of which those from [`REAL`] are floating-point numbers.
const NUMBERS: [(&str, i64); 7] = [
    ("Byte", 10),
    ("Short", 11),
    ("Char", 12),
    ("Int", 13),
    ("Long", 14),
    ("Float", REAL),
    ("Double", 16),
];
const REAL: i64 = 15;
const LAST_NUMBER: i64 = 16;
const FUNCTION: i64 = 2;

fn eq(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    prim(PrimOp::Eq, vec![a, b])
}

fn both(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if_else(a, b, bool_lit(false)) // default: `&&`
}

/// `ty` as a program writes it. A part that is not known is `?`.
fn written(ty: &Ty) -> String {
    let list = |types: &[&Ty]| {
        let types: Vec<String> = types.iter().map(|t| written(t)).collect();
        types.join(", ")
    };
    match ty.spine() {
        (Ty::Pi { dom, cod, .. }, _) => format!("{} => {}", written(dom), written(cod)),
        (head, args) => match head.head_con() {
            None => "?".to_owned(),
            Some(name) if name.starts_with("_Tuple") => format!("({})", list(&args)),
            Some("|") => {
                let types: Vec<String> = args.iter().map(|t| written(t)).collect();
                types.join(" | ")
            }
            Some(name) if args.is_empty() => symbol_name(name.trim_end_matches('$')),
            Some(name) => format!("{}[{}]", symbol_name(name), list(&args)),
        },
    }
}

/// The text of the arguments of `ty`, empty if no value has one of them.
fn written_arguments(ty: &Ty) -> String {
    let args: Vec<Ty> = match ty {
        Ty::Pi { .. } => vec![ty.clone()],
        _ => ty.spine().1.into_iter().cloned().collect(),
    };
    if args.iter().all(|a| *a == Ty::con("Nothing")) {
        return String::new();
    }
    let args: Vec<String> = args.iter().map(written).collect();
    args.join(", ")
}

impl LowerCtx {
    /// The type of the pattern `node` if its value is an `Any`.
    pub(super) fn unboxed_type(&self, node: &CstNode) -> Option<Ty> {
        self.marked(node, UNBOX)
    }

    /// The type of the literal `node` if it is a pattern for an `Any`.
    pub(super) fn compared_type(&self, node: &CstNode) -> Option<Ty> {
        self.marked(node, EQUALS)
    }

    fn marked(&self, node: &CstNode, mark: &str) -> Option<Ty> {
        match self.type_at(node)? {
            Ty::App(head, ty) if **head == Ty::con(mark) => Some((**ty).clone()),
            _ => None,
        }
    }

    fn kind(&self, ty: &Ty) -> i64 {
        if matches!(ty, Ty::Pi { .. }) {
            return FUNCTION;
        }
        let Some(name) = ty.head_con() else {
            return UNKNOWN;
        };
        let class = name.trim_end_matches('$');
        if let Some((_, kind)) = NUMBERS.iter().find(|(n, _)| *n == name) {
            *kind
        } else if name == "|" || self.tells_type(class) || name.ends_with('$') {
            CLASS
        } else {
            i64::from(ctor_hash(name)) + (1 << 32)
        }
    }

    // ---- Values --------------------------------------------------------------------

    /// `e` where `node` needs a value of another form.
    pub(super) fn changed_at(&mut self, node: &CstNode, e: TypedExpr) -> TypedExpr {
        let change = self.type_table().and_then(|t| t.change(place_of(node)));
        match change.cloned() {
            Some(change) => self.changed(e, &change),
            None => e,
        }
    }

    /// The value `e` with its form changed.
    pub(super) fn changed(&mut self, e: TypedExpr, change: &Change) -> TypedExpr {
        let Change {
            line,
            column,
            from,
            to,
        } = change;
        if e.full == *to {
            return e;
        }
        let e = self.of_type(e, from);
        if *to == Ty::con("Any") {
            return self.as_any(from, e);
        }
        let text = format!(
            "{line}:{column}: unsupported conversion from `{}` to `{}`",
            written(from),
            written(to)
        );
        let expr = let_in(self.fresh.fresh("_u"), e.expr, self.stop(&text));
        TypedExpr {
            full: to.clone(),
            ..TypedExpr::scalar(expr)
        }
    }

    /// The value `e` of the type `ty` as an `Any`.
    fn as_any(&mut self, ty: &Ty, e: TypedExpr) -> TypedExpr {
        let known = e.known_type();
        let ty = if is_determined(ty) { ty } else { &known };
        let expr = self.boxed(ty, e.expr);
        TypedExpr {
            full: Ty::con("Any"),
            ..TypedExpr::scalar(expr)
        }
    }

    /// The value `x` of the type `ty` as an `Any`.
    pub(super) fn boxed(&mut self, ty: &Ty, x: FrontendExpr) -> FrontendExpr {
        let head = ty.head_con().unwrap_or_default();
        if ["Any", "Null", "Nothing"].contains(&head) {
            return x;
        }
        let tag = self.ctors.get_or_register(BOX, 2);
        let of_type = self.type_value(ty);
        let is_plain =
            NUMBERS.iter().any(|(n, _)| *n == head) || ["Boolean", "Unit"].contains(&head);
        if is_plain || !is_determined(ty) {
            return make_con(tag, BOX, vec![of_type, x]);
        }
        let v = self.fresh.fresh("_v");
        let pair = make_con(tag, BOX, vec![of_type, var(&v)]);
        let_in(v.clone(), x, if_else(is_null(&v), var(&v), pair))
    }

    /// The value for the type `ty` in an `Any`.
    fn type_value(&mut self, ty: &Ty) -> FrontendExpr {
        let f = self.type_function(Relation::Any, ty, |ctx, _| {
            let [x, a, b] = ["_x", "_a", "_b"].map(|n| ctx.fresh.fresh(n));
            let known = |ctx: &Self, relation| ctx.is_known(relation, ty);
            let text = if known(ctx, Relation::Text) {
                ctx.text_of(ty, var(&x))
            } else {
                ctx.stop(" cannot determine the type of a value")
            };
            let same = if known(ctx, Relation::Equality) {
                ctx.equal(ty, var(&a), var(&b))
            } else {
                ctx.stop(" cannot determine the type of a value")
            };
            let none = BTreeSet::new();
            let text = ctx.lift_closure(vec![x], text, &none);
            let same = ctx.lift_closure(vec![a, b], same, &none);
            let tag = ctx.ctors.get_or_register(TYPE, TYPE_ARITY);
            let fields = vec![
                int(ctx.kind(ty)),
                str_lit(written(ty)),
                str_lit(written_arguments(ty)),
                text,
                same,
            ];
            (Vec::new(), make_con(tag, TYPE, fields))
        });
        app(f, Vec::new())
    }

    /// `body` with the variables for the type and the value of the pair `x`.
    fn opened(
        &mut self,
        x: &str,
        body: impl FnOnce(&mut Self, &str, &str) -> FrontendExpr,
    ) -> FrontendExpr {
        let [ty, value] = ["_type", "_value"].map(|n| self.fresh.fresh(n));
        let body = body(self, &ty, &value);
        let alt = FrontendAlt {
            tag: self.ctors.get_or_register(BOX, 2),
            ctor_name: BOX.to_owned(),
            bindings: vec![ty, value],
            body,
        };
        let stop = self.stop(" cannot determine the type of a value");
        case_expr(var(x), vec![alt], Some(stop))
    }

    /// The field `index` of the type `ty`.
    fn type_field(&mut self, ty: &str, index: usize) -> FrontendExpr {
        let fields: Vec<String> = (0..TYPE_ARITY).map(|_| self.fresh.fresh("_f")).collect();
        let alt = FrontendAlt {
            tag: self.ctors.get_or_register(TYPE, TYPE_ARITY),
            ctor_name: TYPE.to_owned(),
            body: var(&fields[index]),
            bindings: fields,
        };
        case_expr(var(ty), vec![alt], None)
    }

    /// The kind of the value of the `Any` `x`. A value that is no pair stops the program: its type
    /// got lost.
    fn kind_of(&mut self, x: &str) -> FrontendExpr {
        let ty = Ty::con("Any");
        let f = self.type_function(Relation::Any, &ty, |ctx, _| {
            let x = ctx.fresh.fresh("_x");
            let lost = |ctx: &mut Self| ctx.stop(" cannot determine the type of a value");
            let null = if_else(eq(var(&x), int(0)), int(NULL), lost(ctx));
            let kind = ctx.opened(&x, |ctx, ty, _| {
                let k = ctx.fresh.fresh("_k");
                let unknown = eq(var(&k), int(UNKNOWN));
                let known = if_else(unknown, lost(ctx), var(&k));
                let_in(k, ctx.type_field(ty, 0), known)
            });
            (vec![x.clone()], if_else(is_null(&x), null, kind))
        });
        app(f, vec![var(x)])
    }

    /// The function for the text of an `Any`.
    pub(super) fn any_text(&mut self) -> (Vec<String>, FrontendExpr) {
        let x = self.fresh.fresh("_x");
        let kind = self.kind_of(&x);
        let text = self.opened(&x, |ctx, ty, value| {
            call_closure(ctx.type_field(ty, 3), vec![var(value)])
        });
        let body = if_else(eq(kind, int(NULL)), str_lit("null"), text);
        (vec![x], body)
    }

    /// The function that compares two values of the type `Any`: numbers by their value, and others
    /// if they are of one kind.
    pub(super) fn any_equality(&mut self) -> (Vec<String>, FrontendExpr) {
        let [x, y, kx, ky] = ["_x", "_y", "_kx", "_ky"].map(|n| self.fresh.fresh(n));
        let (kind_x, kind_y) = (self.kind_of(&x), self.kind_of(&y));
        let is_number = |k: &str| {
            let low = prim(PrimOp::Ge, vec![var(k), int(NUMBERS[0].1)]);
            let high = prim(PrimOp::Le, vec![var(k), int(LAST_NUMBER)]);
            both(low, high)
        };
        let is_real = |k: &str| prim(PrimOp::Ge, vec![var(k), int(REAL)]);
        let real =
            |k: &str, v: &str| if_else(is_real(k), var(v), prim(PrimOp::IntToFloat, vec![var(v)]));
        let same = self.opened(&x, |ctx, a, v| {
            ctx.opened(&y, |ctx, b, w| {
                let reals = prim(PrimOp::FEq, vec![real(&kx, v), real(&ky, w)]);
                let has_real = if_else(is_real(&kx), bool_lit(true), is_real(&ky));
                let numbers = if_else(has_real, reals, eq(var(v), var(w)));
                let others = ctx.equal_values(a, v, b, w);
                let others = both(eq(var(&kx), var(&ky)), others);
                if_else(both(is_number(&kx), is_number(&ky)), numbers, others)
            })
        });
        let is_null = |k: &str| eq(var(k), int(NULL));
        let has_null = if_else(is_null(&kx), bool_lit(true), is_null(&ky));
        let body = if_else(has_null, eq(var(&kx), var(&ky)), same);
        let body = let_in(kx, kind_x, let_in(ky, kind_y, body));
        (vec![x, y], body)
    }

    /// Whether the value `v` of the type `a` equals `w` of the type `b`, which has the same kind.
    fn equal_values(&mut self, a: &str, v: &str, b: &str, w: &str) -> FrontendExpr {
        let [args_a, args_b] = ["_args", "_args"].map(|n| self.fresh.fresh(n));
        let is = |x: &str, y: FrontendExpr| prim(PrimOp::StrEq, vec![var(x), y]);
        let compare =
            |ctx: &mut Self, ty: &str| call_closure(ctx.type_field(ty, 4), vec![var(v), var(w)]);
        let (first, second) = (compare(self, a), compare(self, b));
        // No value has the arguments of `Nil`.
        let is_first = if_else(
            is(&args_a, var(&args_b)),
            bool_lit(true),
            is(&args_b, str_lit("")),
        );
        let (from, to) = (self.type_field(b, 1), self.type_field(a, 1));
        let stop = self.stop_conversion("", from, to);
        let rest = if_else(is(&args_a, str_lit("")), second, stop);
        let body = if_else(is_first, first, rest);
        let (read_a, read_b) = (self.type_field(a, 2), self.type_field(b, 2));
        let_in(args_a, read_a, let_in(args_b, read_b, body))
    }

    /// Code that stops at a value whose elements have other types than the program needs.
    fn stop_conversion(
        &mut self,
        place: &str,
        from: FrontendExpr,
        to: FrontendExpr,
    ) -> FrontendExpr {
        let start = format!("{}:{place} unsupported conversion from `", self.file);
        let line = concat([str_lit(start), from, str_lit("` to `"), to, str_lit("`\n")]);
        unsupported_text(&mut self.fresh, line)
    }

    /// `==` of two values of which one is an `Any`, with both as an `Any`.
    pub(super) fn same_forms(&mut self, l: TypedExpr, r: TypedExpr) -> (TypedExpr, TypedExpr) {
        let any = Ty::con("Any");
        let (a, b) = (l.known_type(), r.known_type());
        if (a == any) == (b == any) {
            return (l, r);
        }
        (self.as_any(&a, l), self.as_any(&b, r))
    }

    /// `a.equals(b)` where one of them is an `Any`: numbers of different types are not equal.
    pub(super) fn any_equals(&mut self, a: TypedExpr, b: TypedExpr) -> TypedExpr {
        let (a, b) = self.same_forms(a, b);
        let [x, y] = ["_x", "_y"].map(|n| self.fresh.fresh(n));
        let same_kind = eq(self.kind_of(&x), self.kind_of(&y));
        let same = both(same_kind, self.equal(&Ty::con("Any"), var(&x), var(&y)));
        TypedExpr::boolean(let_in(x, a.expr, let_in(y, b.expr, same)))
    }

    /// Whether the `Any` `y` holds the instance `x`.
    pub(super) fn is_the_same(&mut self, x: &str, y: &str) -> FrontendExpr {
        let kind = self.kind_of(y);
        let same = self.opened(y, |_, _, value| eq(var(x), var(value)));
        both(eq(kind, int(CLASS)), same)
    }

    // ---- Patterns ------------------------------------------------------------------

    /// The pattern for an `Any` that holds a value of the type `ty` that `inner` matches.
    pub(super) fn unboxed_pattern(&mut self, node: &CstNode, ty: &Ty, inner: Pat) -> Pat {
        let start = &node.span.start;
        let place = format!("{}:{}:", start.line, start.column);
        let x = self.fresh.fresh("_tv");
        let kind = self.kind(ty);
        let is_kind = eq(self.kind_of(&x), int(kind));
        let test = self.opened(&x, |ctx, of, value| {
            let class = ty.head_con().map(|c| c.trim_end_matches('$').to_owned());
            let is_class = match class.filter(|_| kind == CLASS) {
                Some(class) => ctx.instance_test(value, &class),
                None => bool_lit(true),
            };
            let wanted = written_arguments(ty);
            let is_checked = matches!(ty, Ty::Pi { .. }) || !ty.spine().1.is_empty();
            if !is_checked || !is_determined(ty) {
                return is_class;
            }
            // The elements of the value do not have the form of the elements that the pattern gives.
            let args = ctx.fresh.fresh("_args");
            let is = |text: &str| prim(PrimOp::StrEq, vec![var(&args), str_lit(text)]);
            let from = ctx.type_field(of, 1);
            let stop = ctx.stop_conversion(&place, from, str_lit(written(ty)));
            let same = if_else(is(&wanted), bool_lit(true), is(""));
            let same = if_else(same, bool_lit(true), stop);
            both(is_class, let_in(args.clone(), ctx.type_field(of, 2), same))
        });
        self.boxed_test(x, both(is_kind, test), inner)
    }

    fn boxed_test(&mut self, x: String, test: FrontendExpr, inner: Pat) -> Pat {
        let name = self.fresh.fresh("_is");
        self.funcs.push(simple_fn(&name, false, vec![x], test));
        let pair = Pat::Con {
            ctor: BOX.to_owned(),
            tag: self.ctors.get_or_register(BOX, 2),
            args: vec![Pat::Wild, inner], // default: the type
        };
        Pat::Test(name, Box::new(pair))
    }

    /// The pattern for a `String` that is equal to `literal`.
    pub(super) fn string_pattern(&mut self, literal: FrontendExpr) -> Pat {
        let x = self.fresh.fresh("_tv");
        let test = string_equals(var(&x), literal);
        let name = self.fresh.fresh("_is");
        self.funcs.push(simple_fn(&name, false, vec![x], test));
        Pat::Test(name, Box::new(Pat::Wild)) // default: the literal
    }

    /// The pattern for an `Any` that is equal to the literal `e` of the type `ty`.
    pub(super) fn equal_pattern(&mut self, ty: &Ty, e: TypedExpr) -> Pat {
        let x = self.fresh.fresh("_tv");
        let literal = self.boxed(ty, e.expr);
        let test = self.equal(&Ty::con("Any"), var(&x), literal);
        let name = self.fresh.fresh("_is");
        self.funcs.push(simple_fn(&name, false, vec![x], test));
        Pat::Test(name, Box::new(Pat::Wild)) // default: the literal
    }
}
