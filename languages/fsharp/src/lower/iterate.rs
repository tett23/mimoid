//! The ranges `first .. step .. last`, and the values that a loop goes through (ADR 0317).

use super::exceptions::{ARGUMENT, raise};
use super::operators::{undetermined, unsupported};
use super::{LowerCtx, TAG_CONS, TAG_NIL, TypedExpr, case_expr, error_at};
use crate::typeck::{CHAR, FLOAT, FLOAT32, core_of, inside_parens, is_plain};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid::mssa::TAG_MUTARRAY;
use mimoid_lang_common::ir::{
    app, bool_lit, call_closure, float_lit, if_else, int, let_in, make_con, p1, p2, rt_putstr,
    str_lit, unit, unsupported as stop, var,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::BTreeSet;

/// The tag of the header of a string.
const TAG_STRING: u32 = 0x5354_5200;

/// The operands of a range. The step is `None` when it is not written.
pub(super) struct Range {
    pub(super) first: TypedExpr,
    pub(super) step: Option<TypedExpr>,
    pub(super) last: TypedExpr,
}

/// How the items of a range are computed.
#[derive(Clone, Copy)]
enum Items {
    Signed,
    Unsigned,
    Float,
    Float32,
}

fn error(message: &str) -> FrontendExpr {
    raise(ARGUMENT, str_lit(message))
}

/// The range that `node` is, also in parentheses and in `seq { ... }`.
pub(super) fn range_of(node: &CstNode) -> Option<&CstNode> {
    let core = inside_parens(node);
    if core.kind == "RangeExpr" {
        return core.has_token("..").then_some(core);
    }
    let [argument] = core.child_rules("ArgExpr")[..] else {
        return None;
    };
    let head = core.child_rule("AppHead")?.collect_text();
    let braces = argument
        .child_rule("Atomic")?
        .child_rule("AtomCore")?
        .child_rule("BraceBody")?;
    match braces.child_rule("BlockAt")?.child_rules("SeqItem")[..] {
        [item] if head.trim() == "seq" && is_plain(item) => {
            let range = core_of(item);
            (range.kind == "RangeExpr" && range.has_token("..")).then_some(range)
        }
        _ => None,
    }
}

impl LowerCtx {
    fn items_of_range(&self, node: &CstNode, range: &Range) -> Result<Items, String> {
        let operands = [Some(&range.first), range.step.as_ref(), Some(&range.last)];
        let ty = operands.into_iter().flatten().find_map(|e| e.ty.as_ref());
        let ty = ty.ok_or_else(|| error_at(node, &undetermined("..")))?;
        if *ty == Ty::con(FLOAT) {
            return Ok(Items::Float);
        }
        if *ty == Ty::con(FLOAT32) {
            return Ok(Items::Float32);
        }
        if *ty == Ty::con(CHAR) {
            return Ok(Items::Signed);
        }
        match self.integer_size(ty) {
            Some((64, false)) => Ok(Items::Unsigned),
            Some(_) => Ok(Items::Signed),
            None => Err(error_at(node, &unsupported("..", ty))),
        }
    }

    /// Call the function `f` with each item of the range at `node`. The operands are computed
    /// once and in the order in which they are written, and the number of items before the
    /// first call, so no item leaves the type.
    pub(super) fn each_in_range(
        &mut self,
        node: &CstNode,
        range: Range,
        f: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        let items = self.items_of_range(node, &range)?;
        let is_float = matches!(items, Items::Float | Items::Float32);
        let one = if is_float { float_lit(1.0) } else { int(1) };
        let step = range.step.map_or(one, |step| step.expr);
        let function = match items {
            Items::Signed => self.integer_range(false),
            Items::Unsigned => self.integer_range(true),
            Items::Float => self.float_range(false),
            Items::Float32 => self.float_range(true),
        };
        let args = vec![range.first.expr, step, range.last.expr, f];
        Ok(app(function, args))
    }

    /// The items of the range at `node` as a list.
    pub(super) fn range(&mut self, node: &CstNode, range: Range) -> Result<TypedExpr, String> {
        let [cell, item, done] = ["_items", "_item", "_done"].map(|n| self.fresh.fresh(n));
        let items = || p1(P::RefGet, var(&cell));
        let more = make_con(TAG_CONS, "_Cons", vec![var(&item), items()]);
        let push = p2(P::RefSet, var(&cell), more);
        let scope = BTreeSet::from([cell.clone(), item.clone()]);
        let push = self.lift_closure(vec![item.clone()], push, &scope);
        let each = self.each_in_range(node, range, push)?;
        let reversed = TypedExpr::scalar(items());
        let list = self.call_library(node, ["__CoreList", "rev"], vec![reversed])?;
        let empty = p1(P::RefNew, make_con(TAG_NIL, "Nil", Vec::new()));
        let body = let_in(done, each, list.expr);
        Ok(TypedExpr::scalar(let_in(cell, empty, body)))
    }

    fn integer_range(&mut self, is_unsigned: bool) -> String {
        // `f x`, and then `left` times the next item.
        let go = self.runtime("range_go", |ctx, name| {
            let next = p2(P::Add, var("x"), var("step"));
            let left = p2(P::Sub, var("left"), int(1));
            let more = app(name, vec![var("f"), next, var("step"), left]);
            let is_last = p2(P::Eq, var("left"), int(0));
            let body = let_in(
                "_seen",
                call_closure(var("f"), vec![var("x")]),
                if_else(is_last, unit(), more),
            );
            ctx.define(name, &["f", "x", "step", "left"], body);
        });
        let part = if is_unsigned {
            "range_unsigned"
        } else {
            "range_signed"
        };
        self.runtime(part, |ctx, name| {
            let is_less = |x: &str, y: &str| {
                let op = if is_unsigned { P::ULt } else { P::Lt };
                p2(op, var(x), var(y))
            };
            let items = |distance: FrontendExpr, step: FrontendExpr| {
                let left = p2(P::UDiv, distance, step);
                app(&go, vec![var("f"), var("first"), var("step"), left])
            };
            let distance = |x: &str, y: &str| p2(P::Sub, var(x), var(y));
            let up = if_else(
                is_less("last", "first"),
                unit(),
                items(distance("last", "first"), var("step")),
            );
            let body = if is_unsigned {
                up
            } else {
                let size = p2(P::Sub, int(0), var("step"));
                let down = if_else(
                    is_less("first", "last"),
                    unit(),
                    items(distance("first", "last"), size),
                );
                if_else(p2(P::Lt, int(0), var("step")), up, down)
            };
            let zero = error("The step of a range cannot be zero. (Parameter 'step')");
            let body = if_else(p2(P::Eq, var("step"), int(0)), zero, body);
            ctx.define(name, &["first", "step", "last", "f"], body);
        })
    }

    /// .NET computes the items from their numbers when the distance is an exact number of steps
    /// that fits `int`, and adds the step to the item before otherwise.
    fn float_range(&mut self, is_single: bool) -> String {
        let round = |x: FrontendExpr| {
            if is_single { p1(P::FRound32, x) } else { x }
        };
        let suffix = if is_single { "32" } else { "" };
        let points = self.runtime(&format!("range_points{suffix}"), |ctx, name| {
            let offset = p2(P::FMul, round(p1(P::IntToFloat, var("i"))), var("step"));
            let item = round(p2(P::FAdd, var("first"), round(offset)));
            let next = p2(P::Add, var("i"), int(1));
            let more = app(
                name,
                vec![var("f"), var("first"), var("step"), next, var("n")],
            );
            let seen = call_closure(var("f"), vec![item]);
            let is_done = p2(P::Lt, var("n"), var("i"));
            let body = if_else(is_done, unit(), let_in("_seen", seen, more));
            ctx.define(name, &["f", "first", "step", "i", "n"], body);
        });
        let sums = self.runtime(&format!("range_sums{suffix}"), |ctx, name| {
            let is_inside = if_else(
                p2(P::FLt, float_lit(0.0), var("step")),
                p2(P::FLe, var("next"), var("last")),
                p2(P::FLe, var("last"), var("next")),
            );
            let more = app(name, vec![var("f"), var("next"), var("step"), var("last")]);
            let rest = if_else(
                p2(P::FEq, var("next"), var("x")),
                unit(),
                if_else(is_inside, more, unit()),
            );
            let next = round(p2(P::FAdd, var("x"), var("step")));
            let seen = call_closure(var("f"), vec![var("x")]);
            let body = let_in("_seen", seen, let_in("next", next, rest));
            ctx.define(name, &["f", "x", "step", "last"], body);
        });
        self.runtime(&format!("range_float{suffix}"), |ctx, name| {
            let is_nan = |x: &str| p2(P::FNe, var(x), var(x));
            let sums = app(&sums, ["f", "first", "step", "last"].map(var).to_vec());
            let toward = if_else(
                p2(P::FLt, var("first"), var("last")),
                p2(P::FLt, float_lit(0.0), var("step")),
                p2(P::FLt, var("step"), float_lit(0.0)),
            );
            let only = call_closure(var("f"), vec![var("first")]);
            let is_single_item = p2(P::FEq, var("first"), var("last"));
            let added = if_else(is_single_item, only, if_else(toward, sums, unit()));
            let checks = [
                (
                    p2(P::FEq, var("step"), float_lit(0.0)),
                    "The step of a range cannot be zero. (Parameter 'step')",
                ),
                (
                    is_nan("first"),
                    "The start of a range cannot be NaN. (Parameter 'n')",
                ),
                (
                    is_nan("step"),
                    "The step of a range cannot be NaN. (Parameter 'step')",
                ),
                (
                    is_nan("last"),
                    "The end of a range cannot be NaN. (Parameter 'm')",
                ),
            ];
            let added = checks
                .into_iter()
                .rev()
                .fold(added, |rest, (is_wrong, why)| {
                    if_else(is_wrong, error(why), rest)
                });
            let count = p1(P::FloatToInt, var("steps"));
            let whole = p2(P::FEq, p1(P::IntToFloat, count.clone()), var("steps"));
            let and = |x, y| if_else(x, y, bool_lit(false));
            let fits = and(
                p2(P::FLe, float_lit(-2_147_483_648.0), var("steps")),
                p2(P::FLe, var("steps"), float_lit(2_147_483_647.0)),
            );
            let args = vec![var("f"), var("first"), var("step"), int(0), count];
            let body = if_else(and(fits, whole), app(&points, args), added);
            let distance = round(p2(P::FSub, var("last"), var("first")));
            let steps = round(p2(P::FDiv, distance, var("step")));
            ctx.define(
                name,
                &["first", "step", "last", "f"],
                let_in("steps", steps, body),
            );
        })
    }

    /// Call the function `f` with each item of the collection `e` at `node`.
    pub(super) fn each(
        &mut self,
        node: &CstNode,
        e: TypedExpr,
        f: FrontendExpr,
    ) -> Result<TypedExpr, String> {
        let (module, items) = if e.is_array {
            ("Array", e)
        } else {
            ("__CoreList", self.list_of(node, e)?)
        };
        self.call_library(node, [module, "iter"], vec![TypedExpr::scalar(f), items])
    }

    /// The items of a collection as a list, by the kind that the header of the value has. The
    /// program stops when the value is no collection.
    pub(super) fn items_by_kind(
        &mut self,
        node: &CstNode,
        e: FrontendExpr,
    ) -> Result<TypedExpr, String> {
        let argument = || TypedExpr::scalar(var("x"));
        let text = self.call_library(node, ["__CoreList", "__textItems"], vec![argument()])?;
        let array = self.call_library(node, ["__CoreList", "ofArray"], vec![argument()])?;
        let name = self.runtime("items", |ctx, name| {
            let kinds = [
                ("Nil", TAG_NIL, 0, var("x")),
                ("_Cons", TAG_CONS, 2, var("x")),
                ("_Kind_String", TAG_STRING, 0, text.expr),
                ("_Kind_Array", TAG_MUTARRAY, 0, array.expr),
            ];
            let alts = kinds.map(|(ctor_name, tag, arity, body)| {
                let mut ctors = ctx.ctors.borrow_mut();
                ctors.register_fixed(ctor_name, tag, arity);
                FrontendAlt {
                    tag,
                    ctor_name: ctor_name.to_owned(),
                    bindings: (0..arity).map(|i| format!("_u{i}")).collect(),
                    body,
                }
            });
            let mut other = || {
                let why = stop(&mut ctx.fresh, "cannot iterate over this value");
                let_in("_place", rt_putstr(var("place")), why)
            };
            let (immediate, wrong) = (other(), other());
            let body = if_else(
                p1(P::ExactIsSmall, var("x")),
                immediate,
                case_expr(var("x"), alts.to_vec(), Some(wrong)),
            );
            ctx.define(name, &["x", "place"], body);
        });
        let place = str_lit(self.place_text(node));
        Ok(TypedExpr::scalar(app(name, vec![e, place])))
    }
}
