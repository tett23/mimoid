//! The runtime functions that a program gets when it uses them (ADR 0305, 3).

use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::float_text::{FloatText, Notation};
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, case_expr, float_lit, if_else, int, make_module, prim,
    simple_fn, str_lit, var,
};
use mimoid_lang_common::read_number;
use mimoid_lang_common::shortest::Precision;
use mimoid_lang_common::single;
use std::collections::BTreeSet;

/// The text of a `Double`, as `Double.toString` of Java 19 and later gives it.
const DOUBLE_TEXT: &str = "scala__runtime__DoubleText";
/// The text of a `Float`.
const FLOAT_TEXT: &str = "scala__runtime__FloatText";
/// The `Float` nearest to a `Double`.
const SINGLE: &str = "scala__runtime__Single";
/// The `Float` nearest to a `Long`.
const LONG_SINGLE: &str = "scala__runtime__LongSingle";
/// The text of a `String` that may be `null`.
const STRING_TEXT: &str = "scala__runtime__StringText";
/// Whether two `String`s that may be `null` are equal.
const STRING_EQUALS: &str = "scala__runtime__StringEquals";

/// Whether a value is `null`, which the integer 0 stands for.
const EQUALS_NULL: &str = "scala__runtime__EqualsNull";

const PAIR: (u32, &str) = (104, "_Tuple2");

const JAVA: Notation<'_> = Notation {
    fixed: (-2, 7),
    whole: ".0",
    lone: ".0",
    exponent: ("E", "E-"),
    exponent_digits: 1,
    nan: "NaN",
    infinity: "Infinity",
};

/// The functions of [`read_number`].
const READ_NUMBER: &str = "scala__runtime__ReadNumber";

/// The `Double` nearest to `n / d` for exact integers.
pub(crate) fn ratio(n: FrontendExpr, d: FrontendExpr) -> FrontendExpr {
    app(format!("{READ_NUMBER}__ratio"), vec![n, d])
}

/// The number in a string that `scala.runtime.Numbers` made, with an exponent.
pub(crate) fn read_double(s: FrontendExpr, fresh: &mut Fresh) -> FrontendExpr {
    let [kind, value] = ["_kind", "_value"].map(|n| fresh.fresh(n));
    let pair = FrontendAlt {
        tag: PAIR.0,
        ctor_name: PAIR.1.to_owned(),
        body: var(&value),
        bindings: vec![kind, value],
    };
    case_expr(app(READ_NUMBER, vec![s]), vec![pair], None)
}

pub(crate) fn float_text(x: FrontendExpr) -> FrontendExpr {
    app(FLOAT_TEXT, vec![x])
}

/// The `Float` nearest to the `Double` `x`.
pub(crate) fn single(x: FrontendExpr) -> FrontendExpr {
    match x {
        FrontendExpr::FloatLit(x) => float_lit(f64::from(x as f32)),
        x => app(SINGLE, vec![x]),
    }
}

/// The `Float` nearest to the integer `n`.
pub(crate) fn integer_single(n: FrontendExpr) -> FrontendExpr {
    match n {
        FrontendExpr::IntLit(n) => float_lit(f64::from(n as f32)),
        n => app(LONG_SINGLE, vec![n]),
    }
}

pub(crate) fn double_text(x: FrontendExpr) -> FrontendExpr {
    app(DOUBLE_TEXT, vec![x])
}

/// Whether the value of a string expression cannot be `null`.
fn is_made(e: &FrontendExpr) -> bool {
    matches!(
        e,
        FrontendExpr::StrLit(_)
            | FrontendExpr::Prim {
                op: PrimOp::Append | PrimOp::IntToStr | PrimOp::CharToStr | PrimOp::StrSlice,
                ..
            }
    ) || matches!(e, FrontendExpr::App { func, .. } if [DOUBLE_TEXT, FLOAT_TEXT, STRING_TEXT].contains(&func.as_str()))
}

pub(crate) fn string_text(s: FrontendExpr) -> FrontendExpr {
    if is_made(&s) {
        s
    } else {
        app(STRING_TEXT, vec![s])
    }
}

pub(crate) fn string_equals(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if is_made(&a) && is_made(&b) {
        prim(PrimOp::StrEq, vec![a, b])
    } else {
        app(STRING_EQUALS, vec![a, b])
    }
}

pub(crate) fn equals_null(x: FrontendExpr) -> FrontendExpr {
    app(EQUALS_NULL, vec![x])
}

/// Whether the variable `x` is `null`, which is an integer. No object or string is one.
pub(crate) fn is_null(x: &str) -> FrontendExpr {
    prim(PrimOp::ExactIsSmall, vec![var(x)])
}

/// The module with the functions of this file that `used` names.
pub(crate) fn module(used: &BTreeSet<String>) -> Option<FrontendCoreModule> {
    let mut funcs: Vec<FrontendFunc> = Vec::new();
    for (name, precision) in [
        (DOUBLE_TEXT, Precision::Double),
        (FLOAT_TEXT, Precision::Single),
    ] {
        if used.contains(name) {
            let text = FloatText {
                name: name.to_owned(),
                pair: PAIR,
            };
            funcs.extend(text.functions_of(&mut Fresh::with_prefix(name), precision));
            // One digit is the nearest of the two-digit numbers: 4.9E-324, not 5.0E-324.
            let body = text.shortest("d", 2, &JAVA);
            funcs.push(simple_fn(name, false, vec!["d".to_owned()], body));
        }
    }
    if used.contains(SINGLE) || used.contains(LONG_SINGLE) {
        let params = vec!["x".to_owned()];
        funcs.push(simple_fn(SINGLE, false, params, single::nearest()));
    }
    if used.contains(LONG_SINGLE) {
        // A `Double` holds 53 bits. Of the 11 bits below those of a large number, only whether one
        // is set changes the `Float`.
        let low = || int(2047);
        let binary = |op, a, b| prim(op, vec![a, b]);
        let carry = binary(PrimOp::Add, binary(PrimOp::BitAnd, var("n"), low()), low());
        let marked = binary(
            PrimOp::BitAnd,
            binary(PrimOp::BitOr, var("n"), carry),
            int(!2047),
        );
        let limit = 1_i64 << 53;
        let is_large = if_else(
            binary(PrimOp::Gt, var("n"), int(limit)),
            bool_lit(true),
            binary(PrimOp::Lt, var("n"), int(-limit)),
        );
        let held = prim(
            PrimOp::IntToFloat,
            vec![if_else(is_large, marked, var("n"))],
        );
        let body = app(SINGLE, vec![held]);
        funcs.push(simple_fn(LONG_SINGLE, false, vec!["n".to_owned()], body));
    }
    if used.iter().any(|f| f.starts_with(READ_NUMBER)) {
        let mut fresh = Fresh::with_prefix(READ_NUMBER);
        funcs.extend(read_number::functions(&mut fresh, READ_NUMBER, PAIR));
    }
    if used.contains(STRING_TEXT) {
        let body = if_else(is_null("s"), str_lit("null"), var("s"));
        funcs.push(simple_fn(STRING_TEXT, false, vec!["s".to_owned()], body));
    }
    if used.contains(STRING_EQUALS) {
        let same = prim(PrimOp::StrEq, vec![var("a"), var("b")]);
        let body = if_else(
            is_null("a"),
            is_null("b"),
            if_else(is_null("b"), bool_lit(false), same),
        );
        let params = vec!["a".to_owned(), "b".to_owned()];
        funcs.push(simple_fn(STRING_EQUALS, false, params, body));
    }
    if used.contains(EQUALS_NULL) {
        let zero = prim(PrimOp::Eq, vec![var("x"), int(0)]);
        let body = if_else(is_null("x"), zero, bool_lit(false));
        funcs.push(simple_fn(EQUALS_NULL, false, vec!["x".to_owned()], body));
    }
    if funcs.is_empty() {
        return None;
    }
    let mut ctors = CtorRegistry::new();
    ctors.register_fixed(PAIR.1, PAIR.0, 2);
    Some(make_module("scala3", ctors, funcs))
}
