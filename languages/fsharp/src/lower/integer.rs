//! The integers of F# (ADR 0312): the arithmetic of each type, the conversions between the types
//! of numbers and from strings, and `bigint`. The messages are those of .NET 8.

use super::choose::library;
use super::exceptions::{self, raise};
use super::operators::{undetermined, unsupported};
use super::{LowerCtx, TAG_TUPLE2, TypedExpr, case_expr};
use crate::typeck::{BIGINT, CHAR, FLOAT, INT, STRING, integer_size, is_integer};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::exact;
use mimoid_lang_common::ir::{app, bind, bool_lit, float_lit, if_else, int, p1, p2, str_lit, var};
use mimoid_lang_common::read_number;
use mimoid_lang_common::types::Ty;
use mimoid_lang_common::width::wrap;

/// The type and the message of an exception of .NET.
pub(super) type Failure = (&'static str, &'static str);

pub(super) const OVERFLOW: Failure = (
    exceptions::OVERFLOW,
    "Arithmetic operation resulted in an overflow.",
);
const DIVISION_BY_ZERO: Failure = (exceptions::DIVIDE_BY_ZERO, "Attempted to divide by zero.");
const NO_NEGATION: Failure = (
    exceptions::OVERFLOW,
    "Negating the minimum value of a twos complement number is invalid.",
);

const TWO63: f64 = 9_223_372_036_854_775_808.0;

/// How the integers of a type are computed.
#[derive(Clone, Copy)]
enum Integers {
    /// The embedded library, whose types are not inferred, computes with 64 bits.
    Machine,
    /// The number of bits, and whether there is a sign.
    Fixed(u32, bool),
    /// `bigint`
    Exact,
}

/// The type that the function `name` converts to. The conversions to floating point numbers are
/// not among them.
pub(super) fn conversion(name: &str) -> Option<&'static str> {
    Some(match name {
        "int" | "int32" => INT,
        "sbyte" | "int8" => "sbyte",
        "byte" | "uint8" => "byte",
        "int16" => "int16",
        "uint16" => "uint16",
        "uint32" | "uint" => "uint32",
        "int64" => "int64",
        "uint64" => "uint64",
        "nativeint" => "nativeint",
        "unativeint" => "unativeint",
        "char" => CHAR,
        "bigint" => BIGINT,
        _ => return None,
    })
}

/// Raise the exception `failure` of .NET.
pub(super) fn exception((name, message): Failure) -> FrontendExpr {
    raise(name, str_lit(message))
}

/// The smallest and the largest value of the integers with fewer than 64 bits.
fn bounds(bits: u32, signed: bool) -> (i64, i64) {
    if signed {
        (-(1 << (bits - 1)), (1 << (bits - 1)) - 1)
    } else {
        (0, (1 << bits) - 1)
    }
}

/// Whether the variable `x` is less than `low` or more than `high`.
fn is_outside(x: &str, (low, high): (i64, i64)) -> FrontendExpr {
    let is_low = p2(P::Lt, var(x), int(low));
    if_else(is_low, bool_lit(true), p2(P::Gt, var(x), int(high)))
}

/// Whether the integers `from` are all among the integers `to`.
fn is_among((from, from_signed): (u32, bool), (to, to_signed): (u32, bool)) -> bool {
    match (from_signed, to_signed) {
        (false, true) => from < to,
        (true, false) => false,
        _ => from <= to,
    }
}

pub(super) fn is_exact(ty: &Ty) -> bool {
    *ty == Ty::con(BIGINT)
}

/// Whether the values of the type `ty` are integers of 64 bits without a sign.
pub(super) fn is_unsigned_64(ty: &Ty) -> bool {
    [Ty::con("uint64"), Ty::con("unativeint")].contains(ty)
}

impl LowerCtx {
    /// Whether the types of the expressions are not inferred here, as in the embedded library.
    pub(super) fn is_untyped(&self) -> bool {
        self.is_stdlib_unit || self.env.inference.tables.get(self.input_index).is_none()
    }

    /// Whether the type that chooses an operation on `operands` is not known (ADR 0303, 5).
    pub(super) fn is_undetermined(&self, operands: &[&TypedExpr]) -> bool {
        let is_unknown = |x: &&TypedExpr| x.ty.is_none() && !x.is_float && !x.is_string;
        !self.is_untyped() && operands.iter().all(is_unknown)
    }

    fn integers(&self, op: &str, ty: Option<&Ty>) -> Result<Integers, String> {
        if self.is_untyped() {
            return Ok(Integers::Machine);
        }
        let ty = ty.ok_or_else(|| undetermined(op))?;
        if is_exact(ty) {
            return Ok(Integers::Exact);
        }
        if *ty == Ty::con(CHAR) {
            return Ok(Integers::Fixed(16, false));
        }
        let (bits, signed) = self.integer_size(ty).ok_or_else(|| unsupported(op, ty))?;
        Ok(Integers::Fixed(bits, signed))
    }

    /// `l op r` for `+`, `-`, `*`, `/` and `%` on integers of one type.
    pub(super) fn integer_arithmetic(
        &mut self,
        op: &str,
        l: TypedExpr,
        r: TypedExpr,
    ) -> Result<TypedExpr, String> {
        let ty = l.ty.or(r.ty);
        let integers = self.integers(op, ty.as_ref())?;
        let (x, y) = (l.expr, r.expr);
        let prim_op = match op {
            "-" => P::Sub,
            "*" => P::Mul,
            "/" => P::Div,
            "%" => P::Mod,
            _ => P::Add,
        };
        let is_division = matches!(op, "/" | "%");
        let e = match integers {
            Integers::Machine => p2(prim_op, x, y),
            Integers::Exact if !is_division => exact::ex(prim_op, x, y),
            Integers::Exact => exact::bind2(&mut self.fresh, x, y, |_, x, y| {
                let divide = if op == "/" { exact::quot } else { exact::rem };
                let is_zero = exact::ex(P::Eq, var(y), exact::lit(0));
                if_else(is_zero, exception(DIVISION_BY_ZERO), divide(var(x), var(y)))
            }),
            Integers::Fixed(bits, signed) if !is_division => wrap(bits, signed, p2(prim_op, x, y)),
            Integers::Fixed(bits, signed) => self.divide(op == "/", (bits, signed), x, y),
        };
        let e = TypedExpr::scalar(e);
        Ok(match &ty {
            Some(ty) => e.of_type(ty),
            None => e,
        })
    }

    /// The quotient or the remainder of integers of `bits` bits. .NET computes those with less
    /// than 32 bits as `int`, so that only their quotient can leave the range.
    fn divide(
        &mut self,
        is_quotient: bool,
        (bits, signed): (u32, bool),
        x: FrontendExpr,
        y: FrontendExpr,
    ) -> FrontendExpr {
        let prim_op = match (is_quotient, signed || bits < 64) {
            (true, true) => P::Div,
            (true, false) => P::UDiv,
            (false, true) => P::Mod,
            (false, false) => P::UMod,
        };
        if matches!(y, FrontendExpr::IntLit(n) if n != 0 && n != -1) {
            return p2(prim_op, x, y);
        }
        exact::bind2(&mut self.fresh, x, y, |_, x, y| {
            let result = p2(prim_op, var(x), var(y));
            let result = match (signed, bits) {
                (true, 32 | 64) => {
                    let least = int(i64::MIN >> (64 - bits));
                    let is_least = p2(P::Eq, var(x), least);
                    let overflow = if_else(is_least, exception(OVERFLOW), result.clone());
                    if_else(p2(P::Eq, var(y), int(-1)), overflow, result)
                }
                (true, _) => wrap(bits, signed, result),
                (false, _) => result,
            };
            let is_zero = p2(P::Eq, var(y), int(0));
            if_else(is_zero, exception(DIVISION_BY_ZERO), result)
        })
    }

    /// `-x` for an integer.
    pub(super) fn integer_negation(&mut self, x: TypedExpr) -> Result<TypedExpr, String> {
        let integers = self.integers("-", x.ty.as_ref())?;
        let e = match integers {
            Integers::Machine => p1(P::Neg, x.expr),
            Integers::Exact => exact::neg(&mut self.fresh, x.expr),
            Integers::Fixed(bits, signed) => wrap(bits, signed, p1(P::Neg, x.expr)),
        };
        Ok(TypedExpr { expr: e, ..x })
    }

    /// `abs x` for an integer.
    pub(super) fn integer_magnitude(&mut self, x: TypedExpr) -> Result<TypedExpr, String> {
        let integers = self.integers("abs", x.ty.as_ref())?;
        let e = bind(&mut self.fresh, x.expr, |f, v| match integers {
            Integers::Fixed(_, false) => var(v),
            Integers::Exact => {
                let minus = exact::neg(f, var(v));
                if_else(exact::ex(P::Lt, var(v), exact::lit(0)), minus, var(v))
            }
            Integers::Machine | Integers::Fixed(..) => {
                let minus = p1(P::Neg, var(v));
                let minus = match integers {
                    Integers::Fixed(bits, _) => {
                        let is_least = p2(P::Eq, var(v), int(i64::MIN >> (64 - bits)));
                        if_else(is_least, exception(NO_NEGATION), minus)
                    }
                    _ => minus,
                };
                if_else(p2(P::Lt, var(v), int(0)), minus, var(v))
            }
        });
        Ok(TypedExpr { expr: e, ..x })
    }

    /// `x ** n` for a `bigint` and an `int`.
    pub(super) fn exact_power(&mut self, x: FrontendExpr, n: FrontendExpr) -> TypedExpr {
        let e = exact::bind2(&mut self.fresh, x, n, |f, x, n| {
            let shown = || p1(P::IntToStr, var(n));
            let message = [
                str_lit("exponent ('"),
                shown(),
                str_lit("') must be a non-negative value. (Parameter 'exponent')"),
                str_lit("\nActual value was "),
                shown(),
                str_lit("."),
            ];
            let message = message.into_iter().reduce(|l, r| p2(P::Append, l, r));
            let error = raise(
                exceptions::OUT_OF_RANGE,
                message.unwrap_or_else(|| str_lit("")),
            );
            let power = exact::builtin("pow", vec![var(x), exact::tag(f, var(n))]);
            if_else(p2(P::Lt, var(n), int(0)), error, power)
        });
        TypedExpr::scalar(e).of_type(&Ty::con(BIGINT))
    }

    /// The function `name`, which converts `x` to the type `to` of integers or characters.
    pub(super) fn convert(
        &mut self,
        name: &str,
        to: &'static str,
        x: TypedExpr,
    ) -> Result<TypedExpr, String> {
        if self.is_untyped() && x.ty.is_none() {
            // The embedded library converts only to `int`.
            let e = if x.is_float {
                p1(P::FloatToInt, x.expr)
            } else {
                x.expr
            };
            return Ok(TypedExpr::scalar(e));
        }
        let target = Ty::con(to);
        let from = match &x.ty {
            Some(ty) => ty.clone(),
            None if x.is_string => Ty::con(STRING),
            None if x.is_float => Ty::con(FLOAT),
            None => return Err(undetermined(name)),
        };
        let size = if to == CHAR {
            Some((16, false))
        } else {
            integer_size(to)
        };
        let e = match size {
            _ if from == target => x.expr,
            None => self.exact_of(name, &from, x)?,
            Some(size) if from == Ty::con(STRING) => self.read_integer(to, size, x.expr),
            Some(size) if x.is_float => self.integer_of_float(size, x.expr),
            Some(size) if is_exact(&from) && to != CHAR => self.integer_of_exact(to, size, x.expr),
            Some(size) => {
                let from = match self.integers(name, Some(&from))? {
                    Integers::Fixed(bits, signed) => (bits, signed),
                    _ => return Err(unsupported(name, &from)),
                };
                if is_among(from, size) {
                    x.expr
                } else {
                    wrap(size.0, size.1, x.expr)
                }
            }
        };
        Ok(TypedExpr::scalar(e).of_type(&target))
    }

    /// The value of a type of integers that the string `s` writes.
    fn read_integer(
        &mut self,
        to: &str,
        (bits, signed): (u32, bool),
        s: FrontendExpr,
    ) -> FrontendExpr {
        if to == CHAR {
            return app(library("__parseChar"), vec![s]);
        }
        // FSharp.Core reads the smaller types as 32 bits, and `unativeint` as `int64`.
        let is_signed = signed || to == "unativeint";
        let read = app(
            library("__parseInteger"),
            vec![s, bool_lit(is_signed), bool_lit(bits == 64)],
        );
        if bits == 32 || (bits == 64 && is_signed == signed) {
            return read;
        }
        bind(&mut self.fresh, read, |_, n| {
            let is_outside = if bits == 64 {
                p2(P::Lt, var(n), int(0))
            } else {
                is_outside(n, bounds(bits, signed))
            };
            if_else(is_outside, exception(OVERFLOW), var(n))
        })
    }

    /// The integer of a floating point number, as .NET 8 converts it on aarch64: the nearest
    /// value of the type for a number outside of it, and 0 for `nan`. The smaller types keep the
    /// low bits of an `int`.
    fn integer_of_float(&mut self, (bits, signed): (u32, bool), d: FrontendExpr) -> FrontendExpr {
        let f = &mut self.fresh;
        match (bits, signed) {
            (64, true) => p1(P::FloatToInt, d),
            (64, false) => bind(f, d, |f, d| {
                let high = p1(P::FloatToInt, p2(P::FSub, var(d), float_lit(TWO63)));
                let high = p2(P::BitXor, high, int(i64::MIN));
                let is_past = p2(P::FLe, float_lit(TWO63 * 2.0), var(d));
                let low = bind(f, p1(P::FloatToInt, var(d)), |_, n| {
                    if_else(p2(P::Lt, var(n), int(0)), int(0), var(n))
                });
                let is_high = p2(P::FLe, float_lit(TWO63), var(d));
                if_else(is_high, if_else(is_past, int(-1), high), low)
            }),
            _ => {
                let (low, high) = bounds(32, signed || bits < 32);
                let nearest = bind(f, p1(P::FloatToInt, d), |_, n| {
                    let not_low = if_else(p2(P::Gt, var(n), int(high)), int(high), var(n));
                    if_else(p2(P::Lt, var(n), int(low)), int(low), not_low)
                });
                if bits < 32 {
                    wrap(bits, signed, nearest)
                } else {
                    nearest
                }
            }
        }
    }

    /// The integer of a `bigint`, which is an exception outside of the range of the type.
    fn integer_of_exact(
        &mut self,
        to: &str,
        (bits, signed): (u32, bool),
        x: FrontendExpr,
    ) -> FrontendExpr {
        let message = match to {
            INT => (
                exceptions::OVERFLOW,
                "Value was either too large or too small for an Int32.",
            ),
            "int64" => (
                exceptions::OVERFLOW,
                "Value was either too large or too small for an Int64.",
            ),
            _ => OVERFLOW,
        };
        let (low, high) = match (bits, signed) {
            (64, true) => (i128::from(i64::MIN), i128::from(i64::MAX)),
            (64, false) => (0, i128::from(u64::MAX)),
            _ => {
                let (low, high) = bounds(bits, signed);
                (i128::from(low), i128::from(high))
            }
        };
        bind(&mut self.fresh, x, |f, x| {
            let is_low = exact::ex(P::Lt, var(x), exact::lit(low));
            let is_high = exact::ex(P::Gt, var(x), exact::lit(high));
            let is_outside = if_else(is_low, bool_lit(true), is_high);
            let word = if_else(
                exact::is_small(x),
                exact::raw(var(x)),
                read_number::low_word(f, var(x)),
            );
            let failure = if to == INT {
                // .NET converts the 32 bits of the magnitude with a check of its own.
                let is_word = exact::ex(P::Lt, var(x), exact::lit(1 << 32));
                let is_positive = exact::ex(P::Gt, var(x), exact::lit(0));
                let has_word = if_else(is_positive, is_word, bool_lit(false));
                if_else(has_word, exception(OVERFLOW), exception(message))
            } else {
                exception(message)
            };
            if_else(is_outside, failure, word)
        })
    }

    /// The `bigint` of a number.
    fn exact_of(&mut self, name: &str, from: &Ty, x: TypedExpr) -> Result<FrontendExpr, String> {
        if x.is_float {
            return Ok(bind(&mut self.fresh, x.expr, |f, d| {
                let is_nan = p2(P::FNe, var(d), var(d));
                let magnitude = p1(P::FAbs, var(d));
                let is_infinite = p2(P::FEq, magnitude, float_lit(f64::INFINITY));
                let infinite = exception((
                    exceptions::OVERFLOW,
                    "BigInteger cannot represent infinity.",
                ));
                let whole = if_else(is_infinite, infinite, exact::truncate(f, var(d)));
                if_else(
                    is_nan,
                    exception((exceptions::OVERFLOW, "The value is not a number.")),
                    whole,
                )
            }));
        }
        if !is_integer(from) {
            return Err(unsupported(name, from));
        }
        Ok(if is_unsigned_64(from) {
            exact::tag_unsigned(&mut self.fresh, x.expr)
        } else {
            exact::tag(&mut self.fresh, x.expr)
        })
    }

    /// `float x`
    pub(super) fn float_of(&mut self, name: &str, x: TypedExpr) -> Result<TypedExpr, String> {
        if x.is_float {
            return Ok(TypedExpr::float(x.expr).of_type(&Ty::con(FLOAT)));
        }
        if self.is_untyped() && x.ty.is_none() && !x.is_string {
            return Ok(TypedExpr::float(p1(P::IntToFloat, x.expr)));
        }
        let e = match &x.ty {
            Some(ty) if is_exact(ty) => self.float_of_exact(x.expr),
            Some(ty) if is_unsigned_64(ty) => bind(&mut self.fresh, x.expr, |_, n| {
                // Half of the number, whose last bit keeps the bit that is lost: the conversion
                // rounds it as it rounds the number.
                let lost = p2(P::BitAnd, var(n), int(1));
                let half = p2(P::BitOr, p2(P::LShr, var(n), int(1)), lost);
                let large = p2(P::FMul, p1(P::IntToFloat, half), float_lit(2.0));
                let is_large = p2(P::Lt, var(n), int(0));
                if_else(is_large, large, p1(P::IntToFloat, var(n)))
            }),
            Some(ty) if *ty == Ty::con(CHAR) || self.integer_size(ty).is_some() => {
                p1(P::IntToFloat, x.expr)
            }
            _ if x.is_string => self.read_float(x.expr),
            Some(ty) => return Err(unsupported(name, ty)),
            None => return Err(undetermined(name)),
        };
        Ok(TypedExpr::float(e).of_type(&Ty::con(FLOAT)))
    }

    /// The functions that read a decimal number and that divide two exact integers.
    fn number_reader(&mut self) -> String {
        self.runtime("read_number", |ctx, name| {
            let pair = (TAG_TUPLE2, "_Tuple2");
            let functions = read_number::functions(&mut ctx.fresh, name, pair);
            ctx.funcs.borrow_mut().extend(functions);
        })
    }

    fn float_of_exact(&mut self, x: FrontendExpr) -> FrontendExpr {
        let ratio = format!("{}__ratio", self.number_reader());
        bind(&mut self.fresh, x, |f, x| {
            let is_negative = || exact::ex(P::Lt, var(x), exact::lit(0));
            let magnitude = if_else(is_negative(), exact::neg(f, var(x)), var(x));
            // Every number from `2^1024` on is infinite.
            let is_past = p2(P::Gt, exact::bit_length(var(x)), int(1024));
            let finite = app(ratio, vec![magnitude, exact::lit(1)]);
            let nearest = if_else(is_past, float_lit(f64::INFINITY), finite);
            let large = bind(f, nearest, |_, d| {
                if_else(is_negative(), p1(P::FNeg, var(d)), var(d))
            });
            let small = p1(P::IntToFloat, exact::raw(var(x)));
            if_else(exact::is_small(x), small, large)
        })
    }

    /// The `float` that the string `s` writes.
    fn read_float(&mut self, s: FrontendExpr) -> FrontendExpr {
        let read = self.number_reader();
        let text = app(library("__floatText"), vec![s]);
        let bindings = [self.fresh.fresh("_kind"), self.fresh.fresh("_float")];
        let value = var(&bindings[1]);
        let alternative = FrontendAlt {
            tag: TAG_TUPLE2,
            ctor_name: "_Tuple2".to_owned(),
            bindings: bindings.to_vec(),
            body: value,
        };
        case_expr(app(read, vec![text]), vec![alternative], None)
    }
}
