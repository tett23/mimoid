//! The text of a `Double`, as `Double.toString` of Java 19 and later gives it (ADR 0305, 3).

use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr};
use mimoid_lang_common::float_text::{FloatText, Notation};
use mimoid_lang_common::ir::{CtorRegistry, Fresh, app, make_module, simple_fn};

/// The function of a `Double` that gives its text.
pub(crate) const DOUBLE_TEXT: &str = "scala__runtime__DoubleText";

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

pub(crate) fn double_text(x: FrontendExpr) -> FrontendExpr {
    app(DOUBLE_TEXT, vec![x])
}

/// The module with [`DOUBLE_TEXT`].
pub(crate) fn module() -> FrontendCoreModule {
    let text = FloatText {
        name: DOUBLE_TEXT.to_owned(),
        pair: PAIR,
    };
    let mut funcs = text.functions(&mut Fresh::with_prefix(DOUBLE_TEXT));
    // One digit is the nearest of the two-digit numbers: 4.9E-324, not 5.0E-324.
    let body = text.shortest("d", 2, &JAVA);
    funcs.push(simple_fn(DOUBLE_TEXT, false, vec!["d".to_owned()], body));
    let mut ctors = CtorRegistry::new();
    ctors.register_fixed(PAIR.1, PAIR.0, 2);
    make_module("scala3", ctors, funcs)
}
