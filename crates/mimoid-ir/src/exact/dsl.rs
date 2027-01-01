//! Expression builders of the exact-integer library (root ADR 0185).

use crate::builtins::ValType;
use crate::frontend_ir::FrontendExpr;
use crate::mcore::{IntKind, PrimOp, Purity};
use std::ops;

/// An expression of the library. The operators work on raw 64-bit integers and wrap.
#[derive(Clone)]
pub(super) struct X(pub(super) FrontendExpr);

/// A function of the library.
pub(super) struct Def {
    pub(super) name: &'static str,
    pub(super) params: Vec<(&'static str, ValType)>,
    pub(super) ret: ValType,
    pub(super) body: X,
}

pub(super) fn v(name: &str) -> X {
    X(FrontendExpr::Var(name.to_owned()))
}

pub(super) fn k(n: i64) -> X {
    X(FrontendExpr::IntLit(n))
}

fn prim(op: PrimOp, args: Vec<X>) -> X {
    X(FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args: args.into_iter().map(|x| x.0).collect(),
    })
}

macro_rules! operator {
    ($trait:ident, $method:ident, $op:ident) => {
        impl ops::$trait for X {
            type Output = X;
            fn $method(self, rhs: X) -> X {
                prim(PrimOp::$op, vec![self, rhs])
            }
        }
        impl ops::$trait<i64> for X {
            type Output = X;
            fn $method(self, rhs: i64) -> X {
                prim(PrimOp::$op, vec![self, k(rhs)])
            }
        }
    };
}

operator!(Add, add, Add);
operator!(Sub, sub, Sub);
operator!(Mul, mul, Mul);
operator!(BitAnd, bitand, BitAnd);
operator!(BitOr, bitor, BitOr);
operator!(BitXor, bitxor, BitXor);
operator!(Shl, shl, Shl);
// `>>` is the logical shift; `sar` is the arithmetic one.
operator!(Shr, shr, LShr);

macro_rules! binary {
    ($($name:ident => $op:ident),* $(,)?) => {
        impl X {
            $(pub(super) fn $name(self, rhs: X) -> X {
                prim(PrimOp::$op, vec![self, rhs])
            })*
        }
    };
}

binary! {
    eq => Eq, ne => Ne, lt => Lt, ge => Ge,
    ult => ULt, ule => ULe, ugt => UGt, uge => UGe,
    udiv => UDiv, sdiv => Div, srem => Mod, sar => AShr, umulhi => UMulHi,
    byte_at => StrByteAt,
}

/// The 64-bit integer of an immediate.
pub(super) fn raw(x: X) -> X {
    prim(PrimOp::ExactSmallVal, vec![x])
}

/// The immediate of a 64-bit integer that fits in 63 bits.
pub(super) fn small(n: X) -> X {
    prim(PrimOp::ExactFromSmall, vec![n])
}

pub(super) fn is_small(x: X) -> X {
    prim(PrimOp::ExactIsSmall, vec![x])
}

/// The number of words of a box.
pub(super) fn len(x: X) -> X {
    prim(PrimOp::ExactLen, vec![x])
}

/// `1` when a box is negative.
pub(super) fn sign(x: X) -> X {
    prim(PrimOp::ExactNeg, vec![x])
}

pub(super) fn word(b: &str, i: X) -> X {
    prim(PrimOp::ExactWord, vec![v(b), i])
}

pub(super) fn str_len(s: &str) -> X {
    prim(PrimOp::StrLen, vec![v(s)])
}

pub(super) fn int_to_str(n: X) -> X {
    prim(PrimOp::IntToStr, vec![n])
}

/// The exact integer of the first `n` words of the box `b`, which nothing else refers to.
pub(super) fn finish(b: &str, n: X, neg: X) -> X {
    prim(PrimOp::ExactFinish, vec![v(b), n, neg])
}

/// The string of the first `bytes` bytes of the box `b`, which nothing else refers to.
pub(super) fn to_str(b: &str, bytes: X) -> X {
    prim(PrimOp::ExactToStr, vec![v(b), bytes])
}

pub(super) fn let_(name: &str, value: X, body: X) -> X {
    X(FrontendExpr::Let {
        name: name.to_owned(),
        value: Box::new(value.0),
        body: Box::new(body.0),
        purity: Some(Purity::MutOrHostEffect),
    })
}

/// Binds each name in turn.
pub(super) fn lets<const N: usize>(bindings: [(&str, X); N], body: X) -> X {
    bindings
        .into_iter()
        .rev()
        .fold(body, |body, (name, value)| let_(name, value, body))
}

pub(super) fn seq(first: X, body: X) -> X {
    let_("_", first, body)
}

pub(super) fn iff(cond: X, then_br: X, else_br: X) -> X {
    X(FrontendExpr::If {
        cond: Box::new(cond.0),
        then_br: Box::new(then_br.0),
        else_br: Box::new(else_br.0),
    })
}

/// `b[i] = w`, then `body`.
pub(super) fn set(b: &str, i: X, w: X, body: X) -> X {
    seq(prim(PrimOp::ExactSetWord, vec![v(b), i, w]), body)
}

/// A call whose result the function returns as it is, with its failure.
pub(super) fn last<const N: usize>(f: &str, args: [X; N]) -> X {
    app(f, args, false)
}

/// The next round of the loop that the library function `f` is.
pub(super) fn again<const N: usize>(f: &str, args: [X; N]) -> X {
    app(f, args, true)
}

fn app<const N: usize>(f: &str, args: [X; N], is_tail: bool) -> X {
    X(FrontendExpr::App {
        func: f.to_owned(),
        args: args.into_iter().map(|x| x.0).collect(),
        is_tail,
    })
}

fn stop(builtin: &str) -> X {
    X(FrontendExpr::BuiltinCall {
        name: builtin.to_owned(),
        args: Vec::new(),
    })
}

/// Stops because the result is above the limit.
pub(super) fn too_large() -> X {
    stop(crate::builtins::NUMERIC_OVERFLOW_BUILTIN)
}

/// How the library goes on after a failure.
#[derive(Clone, Copy)]
pub(super) struct Failures {
    /// Whether the program goes on after a failure, so that every step looks for one.
    pub(super) checked: bool,
}

impl Failures {
    /// Binds `name` to a new box of `words` words. Without the memory, the function returns
    /// `zero` when the program goes on after a failure, and stops otherwise.
    pub(super) fn alloc(self, name: &str, words: X, zero: X, body: X) -> X {
        let (op, on_failure) = if self.checked {
            (PrimOp::ExactFailed, zero)
        } else {
            (PrimOp::ExactIsNull, stop(super::HEAP_LIMIT_BUILTIN))
        };
        let_(
            name,
            prim(PrimOp::ExactNew, vec![words]),
            iff(prim(op, vec![v(name)]), on_failure, body),
        )
    }

    /// Binds `name` to the result of a call. Every call may fail: the fuel may run out.
    pub(super) fn bind<const N: usize>(
        self,
        name: &str,
        f: &str,
        args: [X; N],
        zero: X,
        body: X,
    ) -> X {
        let body = if self.checked {
            iff(prim(PrimOp::ExactFailed, vec![k(0)]), zero, body)
        } else {
            body
        };
        let_(name, app(f, args, false), body)
    }

    /// Makes a call for its effect, then `body`.
    pub(super) fn run<const N: usize>(self, f: &str, args: [X; N], zero: X, body: X) -> X {
        self.bind("_", f, args, zero, body)
    }
}
