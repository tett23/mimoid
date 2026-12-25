//! The numbers of the type `float32`. A `float` holds the value, and every operation rounds its
//! result to 24 bits.
//!
//! The sum, the difference, the product and the quotient of two `float32` that are rounded to
//! `float` and then to `float32` are those that are rounded once, because a `float` has more than
//! twice the bits. The remainder is exact.

use super::operators::{undetermined, unsupported};
use super::{LowerCtx, TypedExpr};
use crate::typeck::FLOAT32;
use mimoid::frontend_ir::{FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{app, float_lit, if_else, int, let_in, p1, p2, var};
use mimoid_lang_common::types::Ty;

/// The bits of the significand of a `float` that a `float32` does not have.
const EXTRA_BITS: u32 = 29;

impl LowerCtx {
    /// Whether `x` is a `float32`. `operation` needs to know which type a floating-point number
    /// has.
    pub(super) fn is_single(&self, operation: &str, x: &TypedExpr) -> Result<bool, String> {
        match &x.ty {
            Some(ty) => Ok(*ty == Ty::con(FLOAT32)),
            // The embedded library is lowered without its types. It has no `float32`.
            // `compile_source` may be called without the inference.
            None if self.env.inference.tables.get(self.input_index).is_none() => Ok(false),
            None if x.is_float && !self.is_stdlib_unit => Err(undetermined(operation)),
            None => Ok(false),
        }
    }

    /// Whether `l op r` is an operation on `float32`.
    pub(super) fn has_single_operands(
        &self,
        op: &str,
        l: &TypedExpr,
        r: &TypedExpr,
    ) -> Result<bool, String> {
        if !l.is_float && !r.is_float {
            return Ok(false);
        }
        let single = Ty::con(FLOAT32);
        match (&l.ty, &r.ty) {
            (Some(a), Some(b)) if a != b && [a, b].contains(&&single) => {
                Err(unsupported(op, &single))
            }
            (None, Some(_)) => self.is_single(op, r),
            (None, None) if !l.is_float => self.is_single(op, r),
            _ => self.is_single(op, l),
        }
    }

    /// The `float32` nearest to the `float` `x`.
    pub(super) fn round_to_single(&mut self, x: FrontendExpr) -> FrontendExpr {
        let name = self.runtime("single", |ctx, name| {
            ctx.define(name, &["x"], nearest_single());
        });
        app(name, vec![x])
    }

    /// `float32 x`
    pub(super) fn single_of(&mut self, x: TypedExpr) -> Result<TypedExpr, String> {
        let operation = "float32";
        if x.is_float {
            return Ok(if self.is_single(operation, &x)? {
                x
            } else {
                TypedExpr::float(self.round_to_single(x.expr))
            });
        }
        let ty = x.ty.ok_or_else(|| undetermined(operation))?;
        // A `float` holds an integer of 32 bits. A larger one would be rounded twice.
        if self.integer_size(&ty).is_none_or(|(bits, _)| bits > 32) {
            return Err(unsupported(operation, &ty));
        }
        let x = p1(P::IntToFloat, x.expr);
        Ok(TypedExpr::float(self.round_to_single(x)))
    }
}

/// The `float32` nearest to `x`, and the one with an even significand when two are as near.
fn nearest_single() -> FrontendExpr {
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
