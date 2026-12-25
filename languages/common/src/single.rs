//! Numbers of single precision, which a `float64` holds.

use crate::ir::{float_lit, if_else, int, let_in, p1, p2, var};
use mimoid::frontend_ir::{FrontendExpr, PrimOp as P};

/// The bits of the significand of a `float64` that a `float32` does not have.
pub(crate) const EXTRA_BITS: u32 = 29;

/// The `float32` nearest to the variable `x` as a `float64`, and the one with an even significand when two are as near.
#[must_use]
pub fn nearest() -> FrontendExpr {
    let smallest_normal = f64::from(f32::MIN_POSITIVE);
    // The last bit of the numbers from `anchor` to `2 * anchor` is the smallest `float32`.
    let anchor = 2_f64.powi(-97);
    let small = let_in(
        "y",
        p2(
            P::FSub,
            p2(P::FAdd, var("a"), float_lit(anchor)),
            float_lit(anchor),
        ),
        if_else(
            p2(P::Lt, var("bits"), int(0)),
            p1(P::FNeg, var("y")),
            var("y"),
        ),
    );
    let unit = 1_i64 << EXTRA_BITS;
    let extra = p2(P::BitAnd, var("bits"), int(unit - 1));
    let last = p2(
        P::BitAnd,
        p2(P::LShr, var("bits"), int(i64::from(EXTRA_BITS))),
        int(1),
    );
    let rounded = if_else(
        p2(P::Gt, p2(P::Add, var("extra"), last), int(unit / 2)),
        p2(P::Add, var("kept"), int(unit)),
        var("kept"),
    );
    // The number after the largest `float32` is infinite.
    let normal = let_in(
        "extra",
        extra,
        let_in(
            "kept",
            p2(P::Sub, var("bits"), var("extra")),
            let_in(
                "y",
                p1(P::BitsToFloat, rounded),
                if_else(
                    p2(P::FLe, float_lit(2_f64.powi(128)), p1(P::FAbs, var("y"))),
                    p2(P::FMul, var("y"), float_lit(f64::INFINITY)),
                    var("y"),
                ),
            ),
        ),
    );
    let finite = p2(P::FLt, var("a"), float_lit(f64::INFINITY));
    let body = if_else(
        p2(P::FLt, var("a"), float_lit(smallest_normal)),
        small,
        if_else(finite, normal, var("x")),
    );
    let_in(
        "bits",
        p1(P::FloatToBits, var("x")),
        let_in("a", p1(P::FAbs, var("x")), body),
    )
}
