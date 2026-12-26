//! The ranges `first .. step .. last` (ADR 0317), and the values that a loop goes through: a
//! collection has the kind that its header tells, and a sequence that is computed as it is read
//! is `_Seq` with the function that begins to read it (ADR 0319).

use super::boxes::{FIELDS, OBJECT, object_mark};
use super::exceptions::{ARGUMENT, raise};
use super::operators::{undetermined, unsupported};
use super::{
    Binding, LowerCtx, TAG_CONS, TAG_NIL, TAG_OBJECT, TAG_SEQ, TypedExpr, case_expr,
    contains_ident, error_at, sequence_mark, unsupported_expression,
};
use crate::typeck::{
    ARRAY, CHAR, FLOAT, FLOAT32, LIST, OBJ, SEQ, STRING, changes_to_sequence, core_of,
    inside_parens, is_plain,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid::mssa::{TAG_BOXED_F64, TAG_BOXED_I64, TAG_MUTARRAY};
use mimoid_lang_common::infer::place_of;
use mimoid_lang_common::ir::{
    app, bool_lit, call_closure, float_lit, if_else, int, let_in, make_con, p1, p2, rt_putstr,
    str_lit, unit, unsupported as stop, var,
};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// The tag of the header of a string.
const TAG_STRING: u32 = 0x5354_5200;

/// A module without names in the environment of a program that may have integers of 64 bits without
/// a sign or values of the type `float32`, which look like those of the other number types. No
/// name of a program has a space.
fn mark(numbers: &str) -> ModulePath {
    ModulePath(vec![format!("numbers of the type {numbers}")])
}

const UNSIGNED_64: &str = "uint64";

/// What [`LowerCtx::number_kind`] gives.
const INTEGER_KIND: i64 = 1;
const FLOAT_KIND: i64 = 2;

/// The marks of the file `cst`.
pub(super) fn number_marks(cst: &CstNode) -> Vec<ModulePath> {
    let tokens = cst.collect_tokens();
    let may_have = |types: &[&str], suffixes: &[&str]| {
        tokens.iter().any(|(_, t)| {
            let t = t.trim_end();
            let is_constant = t.contains(|c: char| c.is_ascii_digit());
            types.iter().any(|w| contains_ident(t, w))
                || is_constant && suffixes.iter().any(|s| t.ends_with(s))
        })
    };
    let unsigned = ["uint64", "unativeint", "UInt64", "UIntPtr"];
    let single = [FLOAT32, "single", "Single"];
    let marks = [
        (UNSIGNED_64, may_have(&unsigned, &["UL", "uL", "un"])),
        (FLOAT32, may_have(&single, &["f", "F"])),
    ];
    let marks = marks.into_iter().filter(|(_, may_have)| *may_have);
    marks.map(|(numbers, _)| mark(numbers)).collect()
}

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

/// Who reads the items of a range.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reader {
    /// The function `f`, which is called with each item.
    Loop,
    /// The reader of a sequence: the range is the function that begins to read it.
    Sequence,
}

impl Reader {
    fn part(self, name: &str) -> String {
        match self {
            Self::Loop => name.to_owned(),
            Self::Sequence => format!("{name}_read"),
        }
    }

    fn end(self) -> FrontendExpr {
        match self {
            Self::Loop => unit(),
            Self::Sequence => sequence_function("__end", vec![unit()]),
        }
    }

    /// Give the reader `item`, and then what `more` gives. `more` uses the variables `captured`.
    fn give(
        self,
        ctx: &mut LowerCtx,
        item: FrontendExpr,
        more: FrontendExpr,
        captured: &[&str],
    ) -> FrontendExpr {
        match self {
            Self::Loop => let_in("_seen", call_closure(var("f"), vec![item]), more),
            Self::Sequence => sequence_function("__item", vec![item, thunk(ctx, more, captured)]),
        }
    }

    /// The items that `items` gives, from the first.
    fn start(self, ctx: &mut LowerCtx, items: FrontendExpr, captured: &[&str]) -> FrontendExpr {
        match self {
            Self::Loop => items,
            Self::Sequence => thunk(ctx, items, captured),
        }
    }
}

/// A call of a function of the library that reads sequences.
pub(super) fn sequence_function(name: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    let module = ModulePath::from_dotted("__Sequence");
    app(qualified_symbol(&module, name), args)
}

fn thunk(ctx: &mut LowerCtx, body: FrontendExpr, captured: &[&str]) -> FrontendExpr {
    let captured = captured.iter().map(|&v| v.to_owned()).collect();
    let param = ctx.fresh.fresh("__unit");
    ctx.lift_closure(vec![param], body, &captured)
}

/// What a sequence was made of, which tells how .NET writes and compares it.
#[derive(Clone, Copy)]
enum Origin {
    Sequence,
    Set,
    /// A list, a set or a map
    Unknown,
    /// `Seq.empty`, which equals every other one
    Empty,
}

/// The sequence that `start` begins to read.
fn sequence(start: FrontendExpr, origin: Origin) -> FrontendExpr {
    make_con(TAG_SEQ, "_Seq", vec![start, int(origin as i64)])
}

/// The kinds of the values of a type `seq`, as [`LowerCtx::sequence_kind`] tells them.
pub(super) const KIND_LIST: i64 = 1;
pub(super) const KIND_ARRAY: i64 = 2;
pub(super) const KIND_STRING: i64 = 3;
pub(super) const KIND_SEQUENCE: i64 = 4;
pub(super) const KIND_SET: i64 = KIND_SEQUENCE + Origin::Set as i64;
pub(super) const KIND_UNKNOWN: i64 = KIND_SEQUENCE + Origin::Unknown as i64;
pub(super) const KIND_EMPTY: i64 = KIND_SEQUENCE + Origin::Empty as i64;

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
    /// How the items of the range at `node` are computed, when the type of an operand is known.
    fn items_of_range(&self, node: &CstNode, range: &Range) -> Result<Option<Items>, String> {
        let operands = [Some(&range.first), range.step.as_ref(), Some(&range.last)];
        let ty = operands.into_iter().flatten().find_map(|e| e.ty.as_ref());
        let Some(ty) = ty else {
            return Ok(None);
        };
        if *ty == Ty::con(FLOAT) {
            return Ok(Some(Items::Float));
        }
        if *ty == Ty::con(FLOAT32) {
            return Ok(Some(Items::Float32));
        }
        if *ty == Ty::con(CHAR) {
            return Ok(Some(Items::Signed));
        }
        match self.integer_size(ty) {
            Some((64, false)) => Ok(Some(Items::Unsigned)),
            Some(_) => Ok(Some(Items::Signed)),
            None => Err(error_at(node, &unsupported("..", ty))),
        }
    }

    /// The operands of the range `node`
    pub(super) fn lower_range(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Range, String> {
        let mut operands = Vec::new();
        for e in node.child_rules("OrExpr") {
            operands.push(self.lower_or_expr(e, env, scope)?);
        }
        let mut operands = operands.into_iter();
        let (first, second) = (operands.next(), operands.next());
        match (first, second, operands.next(), operands.next()) {
            (Some(first), Some(last), None, None) => {
                let step = None;
                Ok(Range { first, step, last })
            }
            (Some(first), step, Some(last), None) => Ok(Range { first, step, last }),
            _ => Err(unsupported_expression(node)),
        }
    }

    /// Call the function `f` with each item of the range at `node`.
    pub(super) fn each_in_range(
        &mut self,
        node: &CstNode,
        range: Range,
        f: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        self.read_range(node, range, Reader::Loop, f)
    }

    /// The range at `node` as a sequence, which computes an item when it is read. The operands
    /// are computed here, as .NET does.
    pub(super) fn sequence_of_range(
        &mut self,
        node: &CstNode,
        range: Range,
    ) -> Result<TypedExpr, String> {
        let start = self.read_range(node, range, Reader::Sequence, unit())?;
        Ok(TypedExpr::scalar(sequence(start, Origin::Sequence)))
    }

    /// The operands are computed once and in the order in which they are written, and the number
    /// of items before the first item, so no item leaves the type.
    fn read_range(
        &mut self,
        node: &CstNode,
        range: Range,
        reader: Reader,
        f: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        match self.items_of_range(node, &range)? {
            Some(items) => Ok(self.read_items(items, range, reader, f)),
            None => Ok(self.read_unknown_range(node, range, reader, f)),
        }
    }

    /// The range at `node` whose type is not known, by the headers of the operands. The program
    /// stops where the headers do not tell which items .NET gives.
    fn read_unknown_range(
        &mut self,
        node: &CstNode,
        range: Range,
        reader: Reader,
        f: FrontendExpr,
    ) -> FrontendExpr {
        let kind = self.number_kind();
        let operands = [Some(range.first), range.step, Some(range.last)];
        let operands: Vec<Option<(String, FrontendExpr)>> = operands
            .into_iter()
            .map(|e| e.map(|e| (self.fresh.fresh("_operand"), e.expr)))
            .collect();
        let f_name = self.fresh.fresh("_f");
        let every = |wanted: i64| {
            operands
                .iter()
                .flatten()
                .rev()
                .fold(bool_lit(true), |rest, (x, _)| {
                    let kind = app(&kind, vec![var(x)]);
                    if_else(p2(P::Eq, kind, int(wanted)), rest, bool_lit(false))
                })
        };
        let of = |i: usize| {
            let operand = operands.get(i).and_then(Option::as_ref);
            operand.map(|(x, _)| TypedExpr::scalar(var(x)))
        };
        let range = || {
            Some(Range {
                first: of(0)?,
                step: of(1),
                last: of(2)?,
            })
        };
        let why = format!("{}{}", self.place_text(node), undetermined(".."));
        let why = stop(&mut self.fresh, &why);
        let mut by_kind = |wanted, items, other| match range() {
            Some(range) => {
                let range = self.read_items(items, range, reader, var(&f_name));
                if_else(every(wanted), range, other)
            }
            None => other,
        };
        let floats = by_kind(FLOAT_KIND, Items::Float, why);
        let body = by_kind(INTEGER_KIND, Items::Signed, floats);
        let body = let_in(f_name.clone(), f, body);
        operands
            .into_iter()
            .flatten()
            .rev()
            .fold(body, |body, (x, e)| let_in(x, e, body))
    }

    /// The function that tells the kind of a number whose type is not known: 1 is an integer whose
    /// order does not depend on its type, 2 a `float`, and 0 another value. A `bigint` that is as
    /// small as an immediate integer looks like one, and has the same items.
    fn number_kind(&mut self) -> String {
        self.runtime("number_kind", |ctx, name| {
            let has = |numbers| ctx.env.modules.contains_key(&mark(numbers));
            let integer = if has(UNSIGNED_64) {
                if_else(p2(P::Le, int(0), var("x")), int(INTEGER_KIND), int(0))
            } else {
                int(INTEGER_KIND)
            };
            let float = int(if has(FLOAT32) { 0 } else { FLOAT_KIND });
            let kinds = [
                ("_Kind_BoxedInt", TAG_BOXED_I64, integer.clone()),
                ("_Kind_BoxedFloat", TAG_BOXED_F64, float),
            ];
            let alts = kinds.map(|(ctor_name, tag, body)| {
                ctx.ctors.borrow_mut().register_fixed(ctor_name, tag, 0);
                FrontendAlt {
                    tag,
                    ctor_name: ctor_name.to_owned(),
                    bindings: Vec::new(),
                    body,
                }
            });
            let body = if_else(
                p1(P::ExactIsSmall, var("x")),
                integer,
                case_expr(var("x"), alts.to_vec(), Some(int(0))),
            );
            ctx.define(name, &["x"], body);
        })
    }

    fn read_items(
        &mut self,
        items: Items,
        range: Range,
        reader: Reader,
        f: FrontendExpr,
    ) -> FrontendExpr {
        let is_float = matches!(items, Items::Float | Items::Float32);
        let one = if is_float { float_lit(1.0) } else { int(1) };
        let step = range.step.map_or(one, |step| step.expr);
        let function = match items {
            Items::Signed => self.integer_range(reader, false),
            Items::Unsigned => self.integer_range(reader, true),
            Items::Float => self.float_range(reader, false),
            Items::Float32 => self.float_range(reader, true),
        };
        let args = vec![range.first.expr, step, range.last.expr, f];
        app(function, args)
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

    fn integer_range(&mut self, reader: Reader, is_unsigned: bool) -> String {
        // `x`, and then `left` times the next item.
        let go = self.runtime(&reader.part("range_go"), |ctx, name| {
            let next = p2(P::Add, var("x"), var("step"));
            let left = p2(P::Sub, var("left"), int(1));
            let more = app(name, vec![var("f"), next, var("step"), left]);
            let is_last = p2(P::Eq, var("left"), int(0));
            let more = if_else(is_last, reader.end(), more);
            let body = reader.give(ctx, var("x"), more, &["f", "x", "step", "left"]);
            ctx.define(name, &["f", "x", "step", "left"], body);
        });
        let part = if is_unsigned {
            "range_unsigned"
        } else {
            "range_signed"
        };
        self.runtime(&reader.part(part), |ctx, name| {
            let is_less = |x: &str, y: &str| {
                let op = if is_unsigned { P::ULt } else { P::Lt };
                p2(op, var(x), var(y))
            };
            let none = reader.start(ctx, reader.end(), &[]);
            let mut items = |distance: FrontendExpr, step: FrontendExpr| {
                let left = p2(P::UDiv, distance, step);
                let items = app(&go, vec![var("f"), var("first"), var("step"), var("left")]);
                let items = reader.start(ctx, items, &["f", "first", "step", "left"]);
                let_in("left", left, items)
            };
            let distance = |x: &str, y: &str| p2(P::Sub, var(x), var(y));
            let up = if_else(
                is_less("last", "first"),
                none.clone(),
                items(distance("last", "first"), var("step")),
            );
            let body = if is_unsigned {
                up
            } else {
                let size = p2(P::Sub, int(0), var("step"));
                let down = if_else(
                    is_less("first", "last"),
                    none,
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
    fn float_range(&mut self, reader: Reader, is_single: bool) -> String {
        let round = |x: FrontendExpr| {
            if is_single { p1(P::FRound32, x) } else { x }
        };
        let suffix = if is_single { "32" } else { "" };
        let points = self.runtime(
            &reader.part(&format!("range_points{suffix}")),
            |ctx, name| {
                let offset = p2(P::FMul, round(p1(P::IntToFloat, var("i"))), var("step"));
                let item = round(p2(P::FAdd, var("first"), round(offset)));
                let next = p2(P::Add, var("i"), int(1));
                let more = app(
                    name,
                    vec![var("f"), var("first"), var("step"), next, var("n")],
                );
                let params = ["f", "first", "step", "i", "n"];
                let given = reader.give(ctx, item, more, &params);
                let is_done = p2(P::Lt, var("n"), var("i"));
                ctx.define(name, &params, if_else(is_done, reader.end(), given));
            },
        );
        let sums = self.runtime(&reader.part(&format!("range_sums{suffix}")), |ctx, name| {
            let is_inside = if_else(
                p2(P::FLt, float_lit(0.0), var("step")),
                p2(P::FLe, var("next"), var("last")),
                p2(P::FLe, var("last"), var("next")),
            );
            let more = app(name, vec![var("f"), var("next"), var("step"), var("last")]);
            let rest = if_else(
                p2(P::FEq, var("next"), var("x")),
                reader.end(),
                if_else(is_inside, more, reader.end()),
            );
            let next = round(p2(P::FAdd, var("x"), var("step")));
            let params = ["f", "x", "step", "last"];
            let body = reader.give(ctx, var("x"), let_in("next", next, rest), &params);
            ctx.define(name, &params, body);
        });
        self.runtime(
            &reader.part(&format!("range_float{suffix}")),
            |ctx, name| {
                let is_nan = |x: &str| p2(P::FNe, var(x), var(x));
                let params = ["f", "first", "step", "last"];
                let sums = app(&sums, params.map(var).to_vec());
                let sums = reader.start(ctx, sums, &params);
                let toward = if_else(
                    p2(P::FLt, var("first"), var("last")),
                    p2(P::FLt, float_lit(0.0), var("step")),
                    p2(P::FLt, var("step"), float_lit(0.0)),
                );
                let only = reader.give(ctx, var("first"), reader.end(), &[]);
                let only = reader.start(ctx, only, &["f", "first"]);
                let none = reader.start(ctx, reader.end(), &[]);
                let is_single_item = p2(P::FEq, var("first"), var("last"));
                let added = if_else(is_single_item, only, if_else(toward, sums, none));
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
                let args = vec![var("f"), var("first"), var("step"), int(0), var("n")];
                let points = reader.start(ctx, app(&points, args), &["f", "first", "step", "n"]);
                let points = let_in("n", count, points);
                let body = if_else(and(fits, whole), points, added);
                let distance = round(p2(P::FSub, var("last"), var("first")));
                let steps = round(p2(P::FDiv, distance, var("step")));
                ctx.define(
                    name,
                    &["first", "step", "last", "f"],
                    let_in("steps", steps, body),
                );
            },
        )
    }

    /// Call the function `f` with each item of the collection `e` at `node`.
    pub(super) fn each(
        &mut self,
        node: &CstNode,
        e: TypedExpr,
        f: FrontendExpr,
    ) -> Result<TypedExpr, String> {
        let module = if e.is_array {
            "Array"
        } else if matches!(self.type_head(node).as_deref(), Some(LIST | "Set")) {
            "__CoreList"
        } else {
            "__Sequence"
        };
        let items = self.collection(node, e)?;
        self.call_library(node, [module, "iter"], vec![TypedExpr::scalar(f), items])
    }

    /// The collection `e` at `node`, whose items a sequence can read. The program stops when the
    /// value of an unknown type is no collection. The items of a map are not pairs in F#.
    pub(super) fn collection(&mut self, node: &CstNode, e: TypedExpr) -> Result<TypedExpr, String> {
        if e.is_array || e.is_string {
            return Ok(e);
        }
        match self.type_head(node).as_deref() {
            Some(LIST | SEQ | ARRAY | STRING | "Set") => Ok(e),
            Some(other) => {
                let why = format!("unsupported collection of the type `{other}`");
                Err(error_at(node, &why))
            }
            None => {
                let name = self.checked_collection();
                let place = str_lit(self.place_text(node));
                Ok(TypedExpr::scalar(app(name, vec![e.expr, place])))
            }
        }
    }

    /// The function that gives a collection back and stops at `place` for another value.
    fn checked_collection(&mut self) -> String {
        let kind = self.collection_kind();
        self.runtime("collection", |ctx, name| {
            let why = stop(&mut ctx.fresh, "cannot iterate over this value");
            let why = let_in("_place", rt_putstr(var("place")), why);
            let is_other = p2(P::Eq, app(&kind, vec![var("x")]), int(0));
            ctx.define(name, &["x", "place"], if_else(is_other, why, var("x")));
        })
    }

    /// The function that tells the kind of a collection by the header of the value: 1 is a list, 2
    /// an array, 3 a string, 4 `_Seq`, and 0 another value.
    fn collection_kind(&mut self) -> String {
        self.runtime("kind", |ctx, name| {
            let kinds = [
                ("Nil", TAG_NIL, 0, 1),
                ("_Cons", TAG_CONS, 2, 1),
                ("_Kind_Array", TAG_MUTARRAY, 0, 2),
                ("_Kind_String", TAG_STRING, 0, 3),
                ("_Seq", TAG_SEQ, 2, 4),
            ];
            let alts = kinds.map(|(ctor_name, tag, arity, kind)| {
                let mut ctors = ctx.ctors.borrow_mut();
                ctors.register_fixed(ctor_name, tag, arity);
                FrontendAlt {
                    tag,
                    ctor_name: ctor_name.to_owned(),
                    bindings: (0..arity).map(|i| format!("_u{i}")).collect(),
                    body: int(kind),
                }
            });
            let body = if_else(
                p1(P::ExactIsSmall, var("x")),
                int(0),
                case_expr(var("x"), alts.to_vec(), Some(int(0))),
            );
            ctx.define(name, &["x"], body);
        })
    }

    /// The kind of `x` of a type `seq`, or 0 for a value that is not one.
    pub(super) fn sequence_kind(&mut self, x: FrontendExpr) -> FrontendExpr {
        let kind = self.collection_kind();
        let name = self.runtime("sequence_kind", |ctx, name| {
            let bindings = ["_u", "origin"].map(str::to_owned).to_vec();
            let alt = FrontendAlt {
                tag: TAG_SEQ,
                ctor_name: "_Seq".to_owned(),
                bindings,
                body: p2(P::Add, var("kind"), var("origin")),
            };
            let is_made = p2(P::Eq, var("kind"), int(KIND_SEQUENCE));
            let of_seq = case_expr(var("x"), vec![alt], None);
            let body = if_else(is_made, of_seq, var("kind"));
            ctx.define(
                name,
                &["x"],
                let_in("kind", app(&kind, vec![var("x")]), body),
            );
        });
        app(name, vec![x])
    }

    /// The value `e` of the type `from` where a `seq` is needed. A set and a map are lists here,
    /// so the sequence remembers that it is no list.
    pub(super) fn as_sequence(&mut self, from: &Ty, to: &Ty, e: TypedExpr) -> TypedExpr {
        let is_sequence = |t: &Ty| [SEQ, LIST].iter().any(|c| t.head_con() == Some(c));
        if e.ty.as_ref().is_some_and(is_sequence) || e.is_array || e.is_string {
            return e;
        }
        let name = if from.head_con() == Some("Set") {
            "__ofSet"
        } else {
            "__ofUnknown"
        };
        TypedExpr::scalar(sequence_function(name, vec![e.expr])).of_type(to)
    }

    /// `x :> T`, which is the cast `target` in `node`. Only the casts to `seq` change a value.
    pub(super) fn sequence_cast(
        &mut self,
        x: TypedExpr,
        node: &CstNode,
        target: &CstNode,
    ) -> TypedExpr {
        let to = self
            .env
            .inference
            .tables
            .get(self.input_index)
            .and_then(|t| t.get(place_of(target)).cloned());
        let from =
            x.ty.clone()
                .unwrap_or_else(|| self.type_before(node, target));
        match to {
            Some(to) if changes_to_sequence(&from, &to) => self.as_sequence(&from, &to, x),
            _ => x,
        }
    }

    /// The value `e` of an unknown type to compare. The program stops when the value is a sequence,
    /// an `obj`, or a list with one. A program that makes none of them is not checked.
    pub(super) fn without_sequence(&mut self, e: TypedExpr) -> TypedExpr {
        let objects = (TAG_OBJECT, OBJECT, FIELDS.len());
        let kinds = [
            (sequence_mark(), "sequence", SEQ, (TAG_SEQ, "_Seq", 2)),
            (object_mark(), "object", OBJ, objects),
        ];
        kinds
            .into_iter()
            .filter(|_| !self.is_stdlib_unit)
            .filter(|(mark, ..)| self.env.has_module(mark))
            .collect::<Vec<_>>()
            .into_iter()
            .fold(e, |e, (_, part, ty, ctor)| self.without(e, part, ty, ctor))
    }

    fn without(
        &mut self,
        e: TypedExpr,
        part: &str,
        ty: &str,
        (tag, ctor, arity): (u32, &str, usize),
    ) -> TypedExpr {
        let has_one = self.runtime(&format!("has_{part}"), |ctx, name| {
            let alt = |tag, ctor: &str, bindings: Vec<String>, body| FrontendAlt {
                tag,
                ctor_name: ctor.to_owned(),
                bindings,
                body,
            };
            let ignored = (0..arity).map(|i| format!("_u{i}")).collect();
            let cell = vec!["head".to_owned(), "tail".to_owned()];
            let of = |x: &str| app(name, vec![var(x)]);
            let items = if_else(of("head"), bool_lit(true), of("tail"));
            let alts = vec![
                alt(tag, ctor, ignored, bool_lit(true)),
                alt(TAG_CONS, "_Cons", cell, items),
            ];
            let body = if_else(
                p1(P::ExactIsSmall, var("x")),
                bool_lit(false),
                case_expr(var("x"), alts, Some(bool_lit(false))),
            );
            ctx.define(name, &["x"], body);
        });
        let name = self.runtime(&format!("without_{part}"), |ctx, name| {
            let why = format!("cannot compare a value of the type `{ty}`");
            let why = stop(&mut ctx.fresh, &why);
            let body = if_else(app(&has_one, vec![var("x")]), why, var("x"));
            ctx.define(name, &["x"], body);
        });
        TypedExpr {
            expr: app(name, vec![e.expr]),
            ..e
        }
    }

    /// The primitives of the embedded library that make and read sequences.
    pub(super) fn lower_sequence_primitive(
        &mut self,
        name: &str,
        args: &[TypedExpr],
    ) -> Option<TypedExpr> {
        let [arg] = args else {
            return None;
        };
        let arg = arg.expr.clone();
        let e = match name {
            // The value with another type
            "__mimoid_cast" => arg,
            "__mimoid_kind" => app(self.collection_kind(), vec![arg]),
            "__mimoid_seq" => sequence(arg, Origin::Sequence),
            "__mimoid_seq_empty" => sequence(arg, Origin::Empty),
            "__mimoid_seq_set" => sequence(arg, Origin::Set),
            "__mimoid_seq_unknown" => sequence(arg, Origin::Unknown),
            "__mimoid_seq_start" => {
                let start = self.fresh.fresh("_start");
                let body = call_closure(var(&start), vec![unit()]);
                let alt = FrontendAlt {
                    tag: TAG_SEQ,
                    ctor_name: "_Seq".to_owned(),
                    bindings: vec![start, self.fresh.fresh("_origin")],
                    body,
                };
                case_expr(arg, vec![alt], None)
            }
            "__mimoid_no_sequence" => stop(&mut self.fresh, "cannot read this value as a sequence"),
            _ => return None,
        };
        Some(TypedExpr::scalar(e))
    }
}
