//! Comparison by structure (ADR 0286): the functions that a program that compares values gets,
//! and the expressions that call them.

use crate::externs;
use crate::stdlib;
use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, PrimOp};
use mimoid::mssa::{
    TAG_BOXED_F64, TAG_BOXED_I64, TAG_BYTEARRAY, TAG_MUTARRAY, TAG_MUTREF, TAG_THUNK,
};
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, case_expr, if_else, int, let_in, make_module, p1, p2, prim,
    simple_fn, unsupported, var,
};
use mimoid_lang_common::lazy_value::{self, LAZY};
use std::collections::{BTreeMap, BTreeSet};

/// The total order: `-1`, `0` or `1`.
const COMPARE: &str = "Mimoid_compare__compare";
/// The order in which `nan` is not ordered: `-1`, `0`, `1`, or `2` when there is no order.
const ORDER: &str = "Mimoid_compare__order";
/// `==` for two values.
const SAME: &str = "Mimoid_compare__same";
const KIND: &str = "Mimoid_compare__kind";
const RANK: &str = "Mimoid_compare__rank";
const CONSTANT: &str = "Mimoid_compare__constant";

/// Ends the name of the function that carries the types of a module from the lowering of the
/// file to [`add_functions`]: each parameter is the constructors of a type, in the order written.
pub(crate) const CTOR_ORDER: &str = "ctor_order";

/// Constructors with arguments come after those without.
const WITH_ARGUMENTS: i64 = 1 << 20;

const TAG_STRING: u32 = 0x5354_5200;
const TAG_CLOSURE: u32 = 0x434C_4F53;

/// What a value is, by the tag of its header. An immediate is an `Int`, and a tag that is not
/// in [`KINDS`] is a `Constructor`.
#[derive(Clone, Copy)]
enum Kind {
    Constructor,
    Int,
    Float,
    Text,
    Array,
    Ref,
    Functional,
}

const KINDS: [(&str, u32, Kind); 8] = [
    ("_Kind_BoxedInt", TAG_BOXED_I64, Kind::Int),
    ("_Kind_Float", TAG_BOXED_F64, Kind::Float),
    ("_Kind_String", TAG_STRING, Kind::Text),
    ("_Kind_Bytes", TAG_BYTEARRAY, Kind::Text),
    ("_Kind_Array", TAG_MUTARRAY, Kind::Array),
    ("_Kind_Ref", TAG_MUTREF, Kind::Ref),
    ("_Kind_Closure", TAG_CLOSURE, Kind::Functional),
    ("_Kind_Thunk", TAG_THUNK, Kind::Functional),
];

/// Whether the form of `e` says that it is an integer: a literal, or a primitive that returns
/// one.
fn is_int(e: &FrontendExpr) -> bool {
    use PrimOp as P;
    match e {
        FrontendExpr::IntLit(_) | FrontendExpr::BoolLit(_) | FrontendExpr::UnitLit => true,
        FrontendExpr::Prim { op, .. } => matches!(
            op,
            P::Add
                | P::Sub
                | P::Mul
                | P::Div
                | P::Mod
                | P::Neg
                | P::BitAnd
                | P::BitOr
                | P::BitXor
                | P::BitNot
                | P::Shl
                | P::AShr
                | P::LShr
                | P::FloatToInt
                | P::StrLen
                | P::ArrayLen
                | P::BytesLen
                | P::BytesGet
                | P::Eq
                | P::Ne
                | P::Lt
                | P::Le
                | P::Gt
                | P::Ge
                | P::FEq
                | P::FNe
                | P::FLt
                | P::FLe
                | P::FGt
                | P::FGe
                | P::StrEq
        ),
        _ => false,
    }
}

/// `a op b` for one of the six comparison operators, when neither side is known to be a float.
pub(crate) fn operator(
    fresh: &mut Fresh,
    op: &str,
    a: FrontendExpr,
    b: FrontendExpr,
) -> FrontendExpr {
    let int_op = match op {
        "=" => PrimOp::Eq,
        "<>" => PrimOp::Ne,
        "<" => PrimOp::Lt,
        "<=" => PrimOp::Le,
        ">" => PrimOp::Gt,
        _ => PrimOp::Ge,
    };
    if is_int(&a) || is_int(&b) {
        return p2(int_op, a, b);
    }
    let text = |e: &FrontendExpr| matches!(e, FrontendExpr::StrLit(_));
    if text(&a) || text(&b) {
        match op {
            "=" => return p2(PrimOp::StrEq, a, b),
            "<>" => return if_else(p2(PrimOp::StrEq, a, b), bool_lit(false), bool_lit(true)),
            _ => {}
        }
    }
    let (x, y) = (fresh.fresh("_ca"), fresh.fresh("_cb"));
    let order = app(ORDER, vec![var(&x), var(&y)]);
    let general = match op {
        "=" => p2(PrimOp::Eq, order, int(0)),
        "<>" => p2(PrimOp::Ne, order, int(0)),
        "<" => p2(PrimOp::Eq, order, int(-1)),
        "<=" => p2(PrimOp::Le, order, int(0)),
        ">" => p2(PrimOp::Eq, order, int(1)),
        // 0 or 1, not -1 or 2.
        _ => p2(PrimOp::ULe, order, int(1)),
    };
    let body = if_else(
        if_else(small(&x), small(&y), bool_lit(false)),
        p2(int_op, var(&x), var(&y)),
        general,
    );
    let_in(&x, a, let_in(&y, b, body))
}

/// `compare a b`.
pub(crate) fn total(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    app(COMPARE, vec![a, b])
}

/// `a == b`: the same immediate or address, or the same constructor without arguments.
pub(crate) fn same(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if is_int(&a) || is_int(&b) {
        return p2(PrimOp::Eq, a, b);
    }
    app(SAME, vec![a, b])
}

/// `a != b`.
pub(crate) fn not_same(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if is_int(&a) || is_int(&b) {
        return p2(PrimOp::Ne, a, b);
    }
    if_else(same(a, b), bool_lit(false), bool_lit(true))
}

fn small(x: &str) -> FrontendExpr {
    p1(PrimOp::ExactIsSmall, var(x))
}

fn alt(tag: u32, name: &str, bindings: Vec<String>, body: FrontendExpr) -> FrontendAlt {
    FrontendAlt {
        tag,
        ctor_name: name.to_owned(),
        bindings,
        body,
    }
}

/// `-1` or `1` as `a` is before or after `b`, else `equal`.
fn sign(a: &str, b: &str, lt: PrimOp, gt: PrimOp, equal: FrontendExpr) -> FrontendExpr {
    if_else(
        p2(lt, var(a), var(b)),
        int(-1),
        if_else(p2(gt, var(a), var(b)), int(1), equal),
    )
}

/// A constructor that the program builds or names in a pattern.
struct UsedCtor {
    name: String,
    tag: u32,
    /// The number of arguments in the registry of the modules.
    declared: usize,
    /// `None` when two types of a module declare it with different numbers of arguments: they
    /// have one tag, so the fields of a value are not known.
    arity: Option<usize>,
    rank: i64,
}

/// The constructors that `e` builds or names in a pattern, by tag, with the numbers of arguments
/// they are built with. A pattern does not give a number: `C _` has one part for any number.
fn used_ctors(e: &FrontendExpr, out: &mut BTreeMap<u32, BTreeSet<usize>>) {
    crate::lower::for_each_expr(e, &mut |e| match e {
        FrontendExpr::MakeCon { tag, fields, .. } => {
            out.entry(*tag).or_default().insert(fields.len());
        }
        FrontendExpr::Case { alts, .. } => {
            for a in alts {
                out.entry(a.tag).or_default();
            }
        }
        _ => {}
    });
}

/// The position of each constructor in its type. When a module declares a constructor twice, the
/// last type gives the position, as it gives the constructor to a name.
fn positions<'a>(types: impl IntoIterator<Item = &'a String>) -> BTreeMap<&'a str, i64> {
    types
        .into_iter()
        .flat_map(|ctors| ctors.split(' '))
        .zip(0..)
        .collect()
}

/// The rank of the constructor `name` (ADR 0286, section 2). An exception has no position: its
/// rank is its tag.
fn rank(name: &str, tag: u32, arity: usize, positions: &BTreeMap<&str, i64>) -> i64 {
    let position = match name {
        "None" | "Nil" | "Some" | "_Cons" => 0,
        _ => match positions.get(name) {
            Some(p) => *p,
            None => return i64::from(tag),
        },
    };
    if arity == 0 {
        position
    } else {
        WITH_ARGUMENTS + position
    }
}

/// The library modules that declare constructors in `names` that have no position yet. The
/// program can name a constructor of a module of which it calls no function.
fn library_types(names: &BTreeSet<&str>, types: &[String]) -> Result<Vec<String>, String> {
    let known: BTreeSet<&str> = types.iter().flat_map(|t| t.split(' ')).collect();
    let modules: BTreeSet<usize> = names
        .iter()
        .filter(|n| !known.contains(*n))
        .filter_map(|n| stdlib::find_name(n.split_once("__")?.0))
        .collect();
    let mut found = Vec::new();
    for i in modules {
        found.extend(crate::lower::library_types(i)?);
    }
    Ok(found)
}

/// Take the functions [`CTOR_ORDER`] out of `mods`, and add the comparison functions that the
/// program calls.
pub(crate) fn add_functions(mods: &mut Vec<FrontendCoreModule>) -> Result<(), String> {
    let mut types: Vec<String> = Vec::new();
    for m in mods.iter_mut() {
        let hidden = |name: &str| name.ends_with(&format!(" {CTOR_ORDER}"));
        for f in &m.funcs {
            if hidden(&f.name) {
                types.extend(f.params.iter().cloned());
            }
        }
        m.funcs.retain(|f| !hidden(&f.name));
    }
    let (mut order, mut identity) = (false, false);
    let mut used = BTreeMap::new();
    for f in mods.iter().flat_map(|m| &m.funcs) {
        crate::lower::for_each_ref(&f.body, &mut |name| {
            order |= name == COMPARE || name == ORDER;
            identity |= name == SAME;
        });
    }
    if !order && !identity {
        return Ok(());
    }
    for f in mods.iter().flat_map(|m| &m.funcs) {
        used_ctors(&f.body, &mut used);
    }
    let mut declared: BTreeMap<u32, (&str, usize)> = BTreeMap::new();
    for c in mods.iter().flat_map(|m| &m.ctors) {
        let entry = declared.entry(c.tag).or_insert((&c.name, c.arity));
        entry.1 = entry.1.max(c.arity);
    }
    let used_names = used
        .keys()
        .filter_map(|t| Some(declared.get(t)?.0))
        .collect();
    types.extend(library_types(&used_names, &types)?);
    let positions = positions(&types);
    let ctors: Vec<UsedCtor> = used
        .iter()
        .filter_map(|(tag, arities)| {
            let (name, declared) = *declared.get(tag)?;
            // Nothing builds a constructor without a number, so any number will do.
            let most = arities.last().copied().unwrap_or(declared);
            Some(UsedCtor {
                name: name.to_owned(),
                tag: *tag,
                declared,
                arity: (arities.len() <= 1).then_some(most),
                rank: rank(name, *tag, most, &positions),
            })
        })
        .collect();
    let module = comparison_module(&ctors, order, identity);
    mods.push(module);
    Ok(())
}

/// The module of the comparison functions: the orders when `order`, and `==` when `identity`.
fn comparison_module(ctors: &[UsedCtor], order: bool, identity: bool) -> FrontendCoreModule {
    let mut f = Fresh::with_prefix("Mimoid_compare__");
    let mut registry = CtorRegistry::new();
    for c in ctors {
        registry.register_fixed(c.name.clone(), c.tag, c.declared);
    }
    lazy_value::register(&mut registry);
    let mut funcs = Vec::new();
    if identity {
        // The constructors without arguments, numbered.
        let constants = ctors
            .iter()
            .filter(|c| c.arity == Some(0))
            .zip(0..)
            .map(|(c, i)| alt(c.tag, &c.name, Vec::new(), int(i)))
            .collect();
        funcs.push(simple_fn(
            CONSTANT,
            true,
            vec!["x".into()],
            case_expr(var("x"), constants, Some(int(-1))),
        ));
        let constant = |x: &str| app(CONSTANT, vec![var(x)]);
        let same = let_in(
            "ca",
            constant("a"),
            if_else(
                p2(PrimOp::Lt, var("ca"), int(0)),
                bool_lit(false),
                p2(PrimOp::Eq, var("ca"), constant("b")),
            ),
        );
        let immediate = if_else(small("a"), bool_lit(true), small("b"));
        funcs.push(simple_fn(
            SAME,
            true,
            vec!["a".into(), "b".into()],
            if_else(
                p2(PrimOp::Eq, var("a"), var("b")),
                bool_lit(true),
                if_else(immediate, bool_lit(false), same),
            ),
        ));
    }
    if order {
        for (name, tag, _) in KINDS {
            registry.register_fixed(name, tag, 0);
        }
        let kinds = KINDS
            .iter()
            .map(|(name, tag, kind)| alt(*tag, name, Vec::new(), int(*kind as i64)))
            .collect();
        funcs.push(simple_fn(
            KIND,
            true,
            vec!["x".into()],
            if_else(
                small("x"),
                int(Kind::Int as i64),
                case_expr(var("x"), kinds, Some(int(Kind::Constructor as i64))),
            ),
        ));
        let ranks = ctors
            .iter()
            .map(|c| {
                let fields = (0..c.arity.unwrap_or(0)).map(|_| f.fresh("_u")).collect();
                let rank = match c.arity {
                    Some(_) => int(c.rank),
                    None => {
                        let name = c.name.rsplit("__").next().unwrap_or(&c.name);
                        let message = format!(
                            "compare: types of a module declare `{name}` with different numbers of arguments"
                        );
                        unsupported(&mut f, &message)
                    }
                };
                alt(c.tag, &c.name, fields, rank)
            })
            .collect();
        funcs.push(simple_fn(
            RANK,
            true,
            vec!["x".into()],
            case_expr(var("x"), ranks, Some(functional())),
        ));
        push_order(COMPARE, true, ctors, &mut f, &mut funcs);
        push_order(ORDER, false, ctors, &mut f, &mut funcs);
    }
    make_module("ocaml", registry, funcs)
}

fn functional() -> FrontendExpr {
    externs::invalid_arg("compare: functional value")
}

/// Add the function `name` that compares two values, for the total order (`total`) or not.
fn push_order(
    name: &str,
    total: bool,
    ctors: &[UsedCtor],
    f: &mut Fresh,
    funcs: &mut Vec<mimoid::frontend_ir::FrontendFunc>,
) {
    let params = || vec!["a".to_owned(), "b".to_owned()];
    let (fields, items, other) = (
        format!("{name}_fields"),
        format!("{name}_items"),
        format!("{name}_other"),
    );
    let ab = |f: &str| app(f, vec![var("a"), var("b")]);
    let both = |k: Kind| p2(PrimOp::Eq, var("ka"), int(k as i64));

    // Two values that are not immediate: the fields of two values of the same constructor, from
    // left to right. The last one is a tail call, so a long list does not use the stack.
    let mut same_ctor: Vec<FrontendAlt> = ctors
        .iter()
        .filter(|c| c.name != LAZY)
        .filter_map(|c| {
            let arity = c.arity.filter(|n| *n > 0)?;
            let xs: Vec<String> = (0..arity).map(|_| f.fresh("_x")).collect();
            let ys: Vec<String> = (0..arity).map(|_| f.fresh("_y")).collect();
            let compare = |i: usize| app(name, vec![var(&xs[i]), var(&ys[i])]);
            let body = (0..arity - 1).rev().fold(compare(arity - 1), |rest, i| {
                let r = f.fresh("_r");
                let next = if_else(p2(PrimOp::Eq, var(&r), int(0)), rest, var(&r));
                let_in(&r, compare(i), next)
            });
            let inner = case_expr(
                var("b"),
                vec![alt(c.tag, &c.name, ys, body)],
                Some(ab(&other)),
            );
            Some(alt(c.tag, &c.name, xs, inner))
        })
        .collect();
    // Two lazy values are compared by their values, and are not computed for it (ADR 0298).
    if let Some(c) = ctors.iter().find(|c| c.name == LAZY) {
        let known = if_else(
            lazy_value::is_known(f, var("a")),
            lazy_value::is_known(f, var("b")),
            bool_lit(false),
        );
        let value = |f: &mut Fresh, x: &str| lazy_value::force_keeping_errors(f, var(x));
        let values = app(name, vec![value(f, "a"), value(f, "b")]);
        let parts = (0..c.declared).map(|_| f.fresh("_u")).collect();
        let body = if_else(known, values, functional());
        same_ctor.push(alt(c.tag, &c.name, parts, body));
    }
    funcs.push(simple_fn(
        &fields,
        true,
        params(),
        case_expr(var("a"), same_ctor, Some(ab(&other))),
    ));

    // Two arrays of the same length, from the index `i`.
    let item = |x: &str| p2(PrimOp::ArrayGet, var(x), var("i"));
    let next = p2(PrimOp::Add, var("i"), int(1));
    funcs.push(simple_fn(
        &items,
        true,
        vec!["a".into(), "b".into(), "i".into()],
        if_else(
            p2(PrimOp::Ge, var("i"), p1(PrimOp::ArrayLen, var("a"))),
            int(0),
            let_in(
                "r",
                app(name, vec![item("a"), item("b")]),
                if_else(
                    p2(PrimOp::Eq, var("r"), int(0)),
                    app(&items, vec![var("a"), var("b"), next]),
                    var("r"),
                ),
            ),
        ),
    ));

    // Every other pair of values.
    let is_nan = |x: &str| p2(PrimOp::FNe, var(x), var(x));
    let no_order = if total {
        if_else(
            is_nan("a"),
            if_else(is_nan("b"), int(0), int(-1)),
            if_else(is_nan("b"), int(1), int(0)),
        )
    } else {
        if_else(is_nan("a"), int(2), if_else(is_nan("b"), int(2), int(0)))
    };
    let of = |f: &str, x: &str| app(f, vec![var(x)]);
    let arrays = let_in(
        "la",
        p1(PrimOp::ArrayLen, var("a")),
        let_in(
            "lb",
            p1(PrimOp::ArrayLen, var("b")),
            sign(
                "la",
                "lb",
                PrimOp::Lt,
                PrimOp::Gt,
                app(&items, vec![var("a"), var("b"), int(0)]),
            ),
        ),
    );
    let cell = |x: &str| prim(PrimOp::RefGet, vec![var(x)]);
    let ctors_differ = let_in(
        "ra",
        of(RANK, "a"),
        let_in(
            "rb",
            of(RANK, "b"),
            sign("ra", "rb", PrimOp::Lt, PrimOp::Gt, int(0)),
        ),
    );
    let ints = || sign("a", "b", PrimOp::Lt, PrimOp::Gt, int(0));
    let same_kind = [
        (Kind::Int, ints()),
        (
            Kind::Float,
            sign("a", "b", PrimOp::FLt, PrimOp::FGt, no_order),
        ),
        (
            Kind::Text,
            externs::compare_strings(f, &[var("a"), var("b")]),
        ),
        (Kind::Array, arrays),
        (Kind::Ref, app(name, vec![cell("a"), cell("b")])),
        (Kind::Constructor, ctors_differ),
    ]
    .into_iter()
    .rev()
    .fold(functional(), |rest, (k, e)| if_else(both(k), e, rest));
    let different = if_else(both(Kind::Int), int(-1), int(1));
    funcs.push(simple_fn(
        &other,
        true,
        params(),
        let_in(
            "ka",
            of(KIND, "a"),
            let_in(
                "kb",
                of(KIND, "b"),
                if_else(p2(PrimOp::Ne, var("ka"), var("kb")), different, same_kind),
            ),
        ),
    ));

    let immediates = if_else(
        small("a"),
        if_else(small("b"), ints(), ab(&other)),
        if_else(small("b"), ab(&other), ab(&fields)),
    );
    let whole = if total {
        // `compare f f` is 0, though a function has no order.
        if_else(p2(PrimOp::Eq, var("a"), var("b")), int(0), immediates)
    } else {
        immediates
    };
    funcs.push(simple_fn(name, true, params(), whole));
}
