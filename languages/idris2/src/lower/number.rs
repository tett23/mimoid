//! The number types of Idris 2 (ADR 0312): their arithmetic, comparisons and literals, `cast`
//! between the primitive types, and the implementations of `Num` and its relatives.
//!
//! `Integer` and `Nat` are exact integers. The other integer types and `Char` are 64-bit integers
//! that are always in the range of their type.

use super::check::{Amount, NumberAs, Prim};
use super::{
    LowerCtx, TAG_TUPLE2, TypedExpr, find_token_kind, lower_idr_constant, unsupported_pattern,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ast_kit::Pat;
use mimoid_lang_common::ir::{
    and, app, bind, bool_lit, call_closure, case_expr, closure, float_lit, if_else, int, let_in,
    make_con, p1, p2, simple_fn, str_lit, var,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Dict;
use mimoid_lang_common::{exact, read_number, width};

/// The interfaces of the arithmetic, a parent before the interfaces that need it.
pub(super) const CLASSES: [&str; 5] = ["Num", "Neg", "Abs", "Fractional", "Integral"];

/// The operators on numbers.
pub(super) const OPERATORS: [&str; 11] = [
    "+", "-", "*", "/", "div", "mod", ".&.", ".|.", "xor", "shiftL", "shiftR",
];

/// The number types.
pub(super) const TYPES: [&str; 12] = [
    "Int", "Integer", "Nat", "Double", "Int8", "Int16", "Int32", "Int64", "Bits8", "Bits16",
    "Bits32", "Bits64",
];

/// Whether the prelude, with `Data.Nat` when `data_nat`, implements the interface `class` for the
/// number type `ty`.
pub(super) fn implements(class: &str, ty: &str, data_nat: bool) -> bool {
    match (class, ty) {
        ("Num", _) => true,
        ("Integral", "Nat") => data_nat,
        (_, "Nat") => false,
        ("Fractional", _) => ty == "Double",
        ("Integral", _) => ty != "Double",
        _ => true,
    }
}

impl Prim {
    /// The primitive type `name`.
    pub(super) fn named(name: &str) -> Option<Self> {
        let fixed = |bits, signed| Some(Self::Fixed { bits, signed });
        match name {
            "Double" => Some(Self::Double),
            "String" => Some(Self::String),
            "Char" => Some(Self::Char),
            "Integer" => Some(Self::Integer),
            "Nat" => Some(Self::Nat),
            "Int" | "Int64" => fixed(64, true),
            "Int8" => fixed(8, true),
            "Int16" => fixed(16, true),
            "Int32" => fixed(32, true),
            "Bits8" => fixed(8, false),
            "Bits16" => fixed(16, false),
            "Bits32" => fixed(32, false),
            "Bits64" => fixed(64, false),
            _ => None,
        }
    }

    /// Whether the values are exact integers.
    fn is_exact(self) -> bool {
        matches!(self, Self::Integer | Self::Nat)
    }

    /// `x`, the result of an operation, in the range of the type.
    fn wrap(self, x: FrontendExpr) -> FrontendExpr {
        match self {
            Self::Fixed { bits, signed } => width::wrap(bits, signed, x),
            _ => x,
        }
    }
}

/// The most constructors that a literal of the type `Fin` becomes.
const FIN_LIMIT: &str = "a literal of the type `Fin` must be from 0 to 1000";

fn fin_depth(neg: bool, words: &[u64]) -> Option<u64> {
    match words {
        [n] if (!neg || *n == 0) && *n <= 1000 => Some(*n),
        _ => None,
    }
}

const BITS64: Prim = Prim::Fixed {
    bits: 64,
    signed: false,
};

/// The words of the digits `digits` in base `radix`, the lowest first.
fn words(digits: &str, radix: u32) -> Option<Vec<u64>> {
    let mut words = vec![0u64];
    for c in digits.chars() {
        let mut carry = u128::from(c.to_digit(radix)?);
        for w in &mut words {
            let next = u128::from(*w) * u128::from(radix) + carry;
            *w = next as u64;
            carry = next >> 64;
        }
        if carry != 0 {
            words.push(carry as u64);
        }
    }
    (!digits.is_empty()).then_some(words)
}

/// The integer of the number token of `c`, or `None` for another constant.
pub(super) fn integer_literal(c: &CstNode) -> Option<Result<Vec<u64>, String>> {
    let tok = find_token_kind(c, "NumberTok")?;
    let text: String = tok.text.trim().chars().filter(|c| *c != '_').collect();
    if text.contains('.') {
        return None;
    }
    let (radix, digits) = match text.get(..2).map(str::to_lowercase).as_deref() {
        Some("0x") => (16, &text[2..]),
        Some("0o") => (8, &text[2..]),
        Some("0b") => (2, &text[2..]),
        _ => (10, text.as_str()),
    };
    Some(words(digits, radix).ok_or_else(|| format!("bad Idris int '{text}'")))
}

/// The number that is the whole of `e`, as in `-5`.
pub(super) fn whole_constant(e: &CstNode) -> Option<&CstNode> {
    let c = e.find_first("Constant")?;
    (find_token_kind(c, "NumberTok").is_some()
        && c.collect_text().trim() == e.collect_text().trim())
    .then_some(c)
}

/// The integer that is the whole of `e`.
pub(super) fn whole_literal(e: &CstNode) -> Option<&CstNode> {
    whole_constant(e).filter(|c| integer_literal(c).is_some())
}

/// The integer of `words`, negative when `neg`, as a value of the type `ty`.
pub(super) fn literal(ty: Prim, neg: bool, words: Vec<u64>) -> FrontendExpr {
    match ty {
        Prim::Nat if neg => exact::lit(0),
        Prim::Integer | Prim::Nat => exact::lit_words(neg, words),
        Prim::Double => {
            let x = words
                .iter()
                .rev()
                .fold(0.0, |x, w| x * 18_446_744_073_709_551_616.0 + *w as f64);
            float_lit(if neg { -x } else { x })
        }
        _ => {
            let low = words[0] as i64;
            int(ty.wrapped(if neg { low.wrapping_neg() } else { low }))
        }
    }
}

impl Prim {
    /// `n` in the range of the type, at compile time.
    fn wrapped(self, n: i64) -> i64 {
        match self {
            Self::Fixed { bits, signed } if bits < 64 => {
                let unused = 64 - bits;
                if signed {
                    (n << unused) >> unused
                } else {
                    (((n as u64) << unused) >> unused) as i64
                }
            }
            _ => n,
        }
    }
}

fn names(ps: &[&str]) -> Vec<String> {
    ps.iter().map(|p| (*p).to_owned()).collect()
}

/// The error of a division by zero, which a result without a use keeps.
fn division_by_zero() -> FrontendExpr {
    FrontendExpr::Throw(Box::new(FrontendExpr::BuiltinCall {
        name: "__division_by_zero".to_owned(),
        args: Vec::new(),
    }))
}

impl LowerCtx {
    /// The operator `name` at `n` on operands of the type `ty`.
    pub(super) fn lower_arithmetic(
        &mut self,
        n: &CstNode,
        name: &str,
        ty: Option<Prim>,
        x: FrontendExpr,
        y: FrontendExpr,
    ) -> Result<TypedExpr, String> {
        let bits = matches!(name, ".&." | ".|." | "xor" | "shiftL" | "shiftR");
        let integer = ty.filter(|t| t.is_exact() || matches!(t, Prim::Fixed { .. }));
        if (!bits || integer.is_none())
            && let Some(stop) = self.undecided(n, name)?
        {
            return Ok(stop);
        }
        let ty = ty.expect("the checker knows the type of a primitive operation");
        if matches!(name, "shiftL" | "shiftR") {
            let amount = self
                .decisions
                .amount(n)
                .and_then(|amount| self.shift_amount(amount, y));
            return match amount {
                Some(y) => Ok(TypedExpr::scalar(self.shift(name == "shiftL", ty, x, y))),
                None => {
                    let message = format!("cannot determine the type of the amount of `{name}`");
                    self.refuse(n, &message)
                }
            };
        }
        let expr = self.arithmetic(name, ty, x, y);
        Ok(TypedExpr {
            expr,
            is_float: ty == Prim::Double,
            is_str: false,
        })
    }

    /// `abs` or `negate` at `n`.
    pub(super) fn lower_sign(
        &mut self,
        n: &CstNode,
        name: &str,
        x: TypedExpr,
    ) -> Result<TypedExpr, String> {
        if let Some(r) = self.lower_decided_name(n, vec![x.clone()], super::IoMode::Make) {
            return r;
        }
        let ty = self.decisions.operands(n).0;
        if let Some(stop) = self.undecided(n, name)? {
            return Ok(stop);
        }
        let ty = ty.expect("the checker knows the type of a primitive operation");
        let expr = if name == "abs" {
            self.absolute(ty, x.expr)
        } else {
            self.negate(ty, x.expr)
        };
        Ok(TypedExpr {
            expr,
            is_float: ty == Prim::Double,
            is_str: false,
        })
    }

    /// The constant `c`, negative when `neg`.
    pub(super) fn lower_constant(&mut self, c: &CstNode, neg: bool) -> Result<TypedExpr, String> {
        let Some(words) = integer_literal(c) else {
            return lower_idr_constant(c);
        };
        let words = words?;
        match self.decisions.literal(c) {
            Ok(NumberAs::Prim(ty)) => Ok(TypedExpr {
                expr: literal(ty, neg, words),
                is_float: ty == Prim::Double,
                is_str: false,
            }),
            Ok(NumberAs::Fin) => {
                let Some(n) = fin_depth(neg, &words) else {
                    return self.refuse(c, FIN_LIMIT);
                };
                let [zero, next] = self.fin_tags();
                let zero = make_con(zero, "FZ", Vec::new());
                Ok(TypedExpr::scalar(
                    (0..n).fold(zero, |x, _| make_con(next, "FS", vec![x])),
                ))
            }
            Ok(NumberAs::Method { iface, index, dict }) => {
                let n = exact::lit_words(neg, words);
                match self.method_value(&iface, index, &dict) {
                    Some((from_integer, _)) => {
                        Ok(TypedExpr::scalar(call_closure(from_integer, vec![n])))
                    }
                    None => self.refuse(c, &format!("unknown interface `{iface}`")),
                }
            }
            Err(message) => self.refuse(c, &message),
        }
    }

    /// The pattern of the constant `c`, negative when `neg`.
    pub(super) fn lower_constant_pat(&mut self, c: &CstNode, neg: bool) -> Result<Pat, String> {
        let words = integer_literal(c).transpose()?;
        let integer = words.is_some();
        let value = match words {
            None => lower_idr_constant(c)?.expr,
            Some(words) => match self.decisions.literal(c) {
                Ok(NumberAs::Prim(ty)) => literal(ty, neg, words),
                Ok(NumberAs::Fin) => {
                    let n = fin_depth(neg, &words).ok_or_else(|| unsupported_pattern(c))?;
                    let [zero, next] = self.fin_tags();
                    let con = |ctor: &str, tag, args| Pat::Con {
                        ctor: ctor.to_owned(),
                        tag,
                        args,
                    };
                    let zero = con("FZ", zero, Vec::new());
                    return Ok((0..n).fold(zero, |p, _| con("FS", next, vec![p])));
                }
                Ok(NumberAs::Method { .. }) if self.decisions.is_data_nat(c) => {
                    let n = fin_depth(neg, &words).ok_or_else(|| unsupported_pattern(c))?;
                    let mut ctor = |name| {
                        self.resolve_pat_ctor(c, name)?
                            .ok_or_else(|| unsupported_pattern(c))
                    };
                    let con = |(ctor, tag), args| Pat::Con { ctor, tag, args };
                    let (zero, next) = (con(ctor("Z")?, Vec::new()), ctor("S")?);
                    return Ok((0..n).fold(zero, |p, _| con(next.clone(), vec![p])));
                }
                Ok(NumberAs::Method { .. }) => return Err(unsupported_pattern(c)),
                Err(message) => {
                    let at = c.span.start;
                    if super::is_stdlib_module(&self.module_path) {
                        let module = self.module_path.dotted();
                        return Ok(Pat::Unsupported(format!(
                            "{module}: {}:{}: {message}",
                            at.line, at.column
                        )));
                    }
                    return Err(format!("{}:{}: {message}", at.line, at.column));
                }
            },
        };
        Ok(match &value {
            FrontendExpr::IntLit(n) => Pat::Int(*n),
            FrontendExpr::BigIntLit { neg, words } => Pat::BigInt {
                neg: *neg,
                words: words.clone(),
            },
            // The sign of an integer literal is in its value.
            FrontendExpr::FloatLit(v) if neg && !integer => Pat::Float(-*v),
            FrontendExpr::FloatLit(v) => Pat::Float(*v),
            _ => return Err(unsupported_pattern(c)),
        })
    }

    fn fin_tags(&mut self) -> [u32; 2] {
        [("FZ", 0), ("FS", 1)].map(|(name, arity)| self.ctors.get_or_register(name, arity))
    }

    /// Whether the first operand of the function at `n` has the order of the 64-bit integers.
    pub(super) fn is_ordered_as_int(&self, n: &CstNode) -> bool {
        match self.decisions.operands(n).0 {
            Some(ty) => matches!(ty, Prim::Fixed { .. } | Prim::Char) && ty != BITS64,
            None => false,
        }
    }

    /// `minus x y` of two `Nat`.
    pub(super) fn nat_minus(&mut self, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
        self.of_exact(Prim::Nat, exact::ex(P::Sub, x, y))
    }

    /// The comparison `op` of two values of the type `ty`; a type without a name here has 64-bit
    /// integers.
    pub(super) fn compare(
        &mut self,
        op: &str,
        ty: Option<Prim>,
        x: FrontendExpr,
        y: FrontendExpr,
    ) -> FrontendExpr {
        let i = ["==", "/=", "<", "<=", ">", ">="]
            .iter()
            .position(|o| *o == op)
            .expect("the operator compares");
        let integer = [P::Eq, P::Ne, P::Lt, P::Le, P::Gt, P::Ge][i];
        match ty {
            Some(Prim::Double) => p2([P::FEq, P::FNe, P::FLt, P::FLe, P::FGt, P::FGe][i], x, y),
            Some(p) if p.is_exact() => exact::cmp(&mut self.fresh, integer, x, y),
            Some(BITS64) => p2([P::Eq, P::Ne, P::ULt, P::ULe, P::UGt, P::UGe][i], x, y),
            _ => p2(integer, x, y),
        }
    }

    /// The arithmetic operation `op` on two values of the type `ty`.
    pub(super) fn arithmetic(
        &mut self,
        op: &str,
        ty: Prim,
        x: FrontendExpr,
        y: FrontendExpr,
    ) -> FrontendExpr {
        match op {
            "div" => return self.euclidean(true, ty, x, y),
            "mod" => return self.euclidean(false, ty, x, y),
            ".&." | ".|." | "xor" => {
                let (op, name) = match op {
                    ".&." => (P::BitAnd, "and"),
                    ".|." => (P::BitOr, "or"),
                    _ => (P::BitXor, "xor"),
                };
                return if ty.is_exact() {
                    self.exact_bits(op, name, x, y)
                } else {
                    p2(op, x, y)
                };
            }
            _ => {}
        }
        let i = ["+", "-", "*", "/"]
            .iter()
            .position(|o| *o == op)
            .expect("the operator is arithmetic");
        let integer = [P::Add, P::Sub, P::Mul, P::Div][i];
        match ty {
            Prim::Double => p2([P::FAdd, P::FSub, P::FMul, P::FDiv][i], x, y),
            _ if ty.is_exact() => exact::ex(integer, x, y),
            _ => ty.wrap(p2(integer, x, y)),
        }
    }

    /// `x` of the type `ty` shifted by the 64-bit integer `n`.
    pub(super) fn shift(
        &mut self,
        left: bool,
        ty: Prim,
        x: FrontendExpr,
        n: FrontendExpr,
    ) -> FrontendExpr {
        match (left, ty) {
            (true, _) if ty.is_exact() => exact::shl(x, n),
            (false, _) if ty.is_exact() => exact::shr(x, n),
            (true, _) => ty.wrap(p2(P::Shl, x, n)),
            (false, BITS64) => p2(P::LShr, x, n),
            (false, _) => p2(P::AShr, x, n),
        }
    }

    /// `op`, a bit operation, on the two's complement of two exact integers.
    fn exact_bits(&mut self, op: P, name: &str, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
        let name = self.gen_sym(&format!("_rt_exact_{name}"));
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let small = exact::tag_fit(p2(op, exact::raw(var("x")), exact::raw(var("y"))));
            // The low 62 bits are small, and what is above them is a shorter number.
            let high = |x: &str| exact::shr(var(x), int(62));
            let low = |x: &str, high: &str| {
                exact::raw(exact::ex(P::Sub, var(x), exact::shl(var(high), int(62))))
            };
            let above = exact::shl(app(&name, vec![var("xh"), var("yh")]), int(62));
            let below = exact::tag_fit(p2(op, low("x", "xh"), low("y", "yh")));
            let large = let_in(
                "xh",
                high("x"),
                let_in("yh", high("y"), exact::ex(P::Add, above, below)),
            );
            let body = if_else(exact::both_small("x", "y"), small, large);
            self.funcs
                .push(simple_fn(&name, false, names(&["x", "y"]), body));
        }
        app(name, vec![x, y])
    }

    /// `-x` for `x` of the type `ty`.
    pub(super) fn negate(&mut self, ty: Prim, x: FrontendExpr) -> FrontendExpr {
        match ty {
            Prim::Double => p1(P::FNeg, x),
            _ if ty.is_exact() => exact::neg(&mut self.fresh, x),
            _ => ty.wrap(p1(P::Neg, x)),
        }
    }

    pub(super) fn absolute(&mut self, ty: Prim, x: FrontendExpr) -> FrontendExpr {
        if ty == Prim::Double {
            return p1(P::FAbs, x);
        }
        if matches!(ty, Prim::Nat | Prim::Fixed { signed: false, .. }) {
            return x;
        }
        let v = self.fresh.fresh("_abs");
        let zero = literal(ty, false, vec![0]);
        let negative = self.compare("<", Some(ty), var(&v), zero);
        let minus = self.negate(ty, var(&v));
        let_in(&v, x, if_else(negative, minus, var(&v)))
    }

    /// The quotient or the remainder of the division whose remainder is not negative, the
    /// `div` and `mod` of the integers. Division by zero stops the program (ADR 0170), as the
    /// missing clause does in Idris 2.
    fn euclidean(
        &mut self,
        quotient: bool,
        ty: Prim,
        x: FrontendExpr,
        y: FrontendExpr,
    ) -> FrontendExpr {
        let [xv, yv, r] = ["_x", "_y", "_r"].map(|n| self.fresh.fresh(n));
        let zero = || literal(ty, false, vec![0]);
        let body = if matches!(ty, Prim::Fixed { signed: false, .. }) {
            let op = if quotient { P::UDiv } else { P::UMod };
            p2(op, var(&xv), var(&yv))
        } else {
            let (quot, rem) = if ty.is_exact() {
                (
                    exact::quot(var(&xv), var(&yv)),
                    exact::rem(var(&xv), var(&yv)),
                )
            } else {
                (
                    p2(P::Div, var(&xv), var(&yv)),
                    p2(P::Mod, var(&xv), var(&yv)),
                )
            };
            let (exact, step) = if quotient {
                (quot, literal(ty, false, vec![1]))
            } else {
                (var(&r), var(&yv))
            };
            let (up, down) = if quotient { ("-", "+") } else { ("+", "-") };
            let above = self.arithmetic(up, ty, exact.clone(), step.clone());
            let below = self.arithmetic(down, ty, exact.clone(), step);
            let positive = self.compare(">", Some(ty), var(&yv), zero());
            let negative = self.compare("<", Some(ty), var(&r), zero());
            // The quotient of the least number and `-1` leaves the range.
            let exact = if quotient { ty.wrap(exact) } else { exact };
            let adjusted = if_else(negative, if_else(positive, above, below), exact);
            let_in(&r, rem, adjusted)
        };
        let is_zero = self.compare("==", Some(ty), var(&yv), zero());
        let body = if_else(is_zero, division_by_zero(), body);
        let_in(&xv, x, let_in(&yv, y, body))
    }

    /// The exact integer of `x` of the integer type `ty` or `Char`.
    fn exact_of(&mut self, ty: Prim, x: FrontendExpr) -> FrontendExpr {
        match ty {
            Prim::Integer | Prim::Nat => x,
            BITS64 => exact::tag_unsigned(&mut self.fresh, x),
            Prim::Fixed { bits: 64, .. } => exact::tag(&mut self.fresh, x),
            _ => exact::tag_fit(x),
        }
    }

    /// The exact integer `x` as a value of the integer type `ty` or `Char`.
    fn of_exact(&mut self, ty: Prim, x: FrontendExpr) -> FrontendExpr {
        match ty {
            Prim::Integer => x,
            Prim::Nat => bind(&mut self.fresh, x, |_, x| {
                let negative = exact::ex(P::Lt, var(x), exact::lit(0));
                if_else(negative, exact::lit(0), var(x))
            }),
            _ => {
                let low = bind(&mut self.fresh, x, |f, x| {
                    let word = read_number::low_word(f, var(x));
                    if_else(exact::is_small(x), exact::raw(var(x)), word)
                });
                self.of_word(ty, low)
            }
        }
    }

    /// The 64-bit integer `x` as a value of the type `ty` with a width, or as a `Char`.
    fn of_word(&mut self, ty: Prim, x: FrontendExpr) -> FrontendExpr {
        if ty != Prim::Char {
            return ty.wrap(x);
        }
        // A number that is not the code of a character gives the character 0.
        bind(&mut self.fresh, x, |_, x| {
            let within = |lo, hi| and(p2(P::Ge, var(x), int(lo)), p2(P::Le, var(x), int(hi)));
            if_else(
                if_else(within(0, 0xd7ff), bool_lit(true), within(0xe000, 0x10_ffff)),
                var(x),
                int(0),
            )
        })
    }

    /// The digits of `x` of the integer type `ty`.
    pub(super) fn show_integer(&mut self, ty: Option<Prim>, x: FrontendExpr) -> FrontendExpr {
        match ty {
            Some(ty) if ty.is_exact() || ty == BITS64 => {
                let x = self.exact_of(ty, x);
                exact::show(&mut self.fresh, x)
            }
            _ => p1(P::IntToStr, x),
        }
    }

    /// The name of the functions of `read_number`, which it adds once.
    fn number_reader(&mut self) -> String {
        let read = self.gen_sym("_rt_read_number");
        if self.rt_emitted.borrow_mut().insert(read.clone()) {
            let fns = read_number::functions(&mut self.fresh, &read, (TAG_TUPLE2, "_Tuple2"));
            self.funcs.extend(fns);
        }
        read
    }

    /// The `Double` nearest to the quotient of the exact integers `n` and `d > 0`.
    fn nearest_double(&mut self, n: FrontendExpr, d: FrontendExpr) -> FrontendExpr {
        let ratio = format!("{}__ratio", self.number_reader());
        let (nv, dv) = (self.fresh.fresh("_n"), self.fresh.fresh("_d"));
        let minus = exact::neg(&mut self.fresh, var(&nv));
        let body = if_else(
            exact::ex(P::Lt, var(&nv), exact::lit(0)),
            p1(P::FNeg, app(&ratio, vec![minus, var(&dv)])),
            app(&ratio, vec![var(&nv), var(&dv)]),
        );
        let_in(&nv, n, let_in(&dv, d, body))
    }

    /// The `Double` nearest to the exact integer `x`.
    fn exact_to_double(&mut self, x: FrontendExpr) -> FrontendExpr {
        let v = self.fresh.fresh("_n");
        let large = self.nearest_double(var(&v), exact::lit(1));
        let small = p1(P::IntToFloat, exact::raw(var(&v)));
        let_in(&v, x, if_else(exact::is_small(&v), small, large))
    }

    /// The exact integer of the `Double` `d` without its fraction. An infinite number and NaN
    /// stop the program, as in Idris 2.
    fn double_exact_of(&mut self, d: FrontendExpr) -> FrontendExpr {
        let name = self.gen_sym("_rt_double_to_integer");
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let whole = exact::truncate(&mut self.fresh, var("d"));
            let shown = self.show_double(var("d"));
            let message = p2(
                P::Append,
                str_lit("Exception in inexact->exact: no exact representation for "),
                p2(P::Append, shown, str_lit("\n")),
            );
            let finite = p2(P::FEq, p2(P::FSub, var("d"), var("d")), float_lit(0.0));
            let body = if_else(finite, whole, FrontendExpr::Throw(Box::new(message)));
            self.funcs
                .push(simple_fn(&name, false, names(&["d"]), body));
        }
        app(name, vec![d])
    }

    /// The number that the string `s` writes, as a `Double` or as an exact integer without the
    /// fraction, and zero when `s` is not a number.
    fn read_number(&mut self, s: FrontendExpr, double: bool) -> FrontendExpr {
        let read = self.number_reader();
        let name = self.gen_sym(if double {
            "_rt_read_double"
        } else {
            "_rt_read_integer"
        });
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let (exact, float) = if double {
                (self.nearest_double(var("n"), var("d")), var("x"))
            } else {
                (
                    exact::quot(var("n"), var("d")),
                    self.double_exact_of(var("x")),
                )
            };
            let pair = |bindings: &[&str], body| {
                vec![FrontendAlt {
                    tag: TAG_TUPLE2,
                    ctor_name: "_Tuple2".to_owned(),
                    bindings: names(bindings),
                    body,
                }]
            };
            let exact = case_expr(var("x"), pair(&["n", "d"], exact), None);
            let body = if_else(p2(P::Eq, var("kind"), int(0)), exact, float);
            let number = app(&read, vec![var("s")]);
            let body = case_expr(number, pair(&["kind", "x"], body), None);
            self.funcs
                .push(simple_fn(&name, false, names(&["s"]), body));
        }
        app(name, vec![s])
    }

    /// `cast` from the type `from` to the type `to`.
    pub(super) fn lower_cast(
        &mut self,
        x: TypedExpr,
        from: Option<Prim>,
        to: Option<Prim>,
    ) -> TypedExpr {
        let from = if x.is_float {
            Some(Prim::Double)
        } else if x.is_str {
            Some(Prim::String)
        } else {
            from
        };
        let (Some(from), Some(to)) = (from, to) else {
            return x;
        };
        if from == to {
            return x;
        }
        let e = x.expr;
        match (from, to) {
            (Prim::Double, Prim::String) => TypedExpr::text(self.show_double(e)),
            (Prim::Char, Prim::String) => TypedExpr::text(p1(P::CharToStr, e)),
            (_, Prim::String) => TypedExpr::text(self.show_integer(Some(from), e)),
            (Prim::String, Prim::Double) => TypedExpr::float(self.read_number(e, true)),
            (_, Prim::Double) => {
                let small = matches!(from, Prim::Fixed { .. } | Prim::Char) && from != BITS64;
                TypedExpr::float(if small {
                    p1(P::IntToFloat, e)
                } else {
                    let e = self.exact_of(from, e);
                    self.exact_to_double(e)
                })
            }
            (Prim::String, _) => {
                let n = self.read_number(e, false);
                TypedExpr::scalar(self.of_exact(to, n))
            }
            (Prim::Double, _) => {
                let n = self.double_exact_of(e);
                TypedExpr::scalar(self.of_exact(to, n))
            }
            _ if from.is_exact() || to.is_exact() => {
                let n = self.exact_of(from, e);
                TypedExpr::scalar(if from == Prim::Nat && to == Prim::Integer {
                    n
                } else {
                    self.of_exact(to, n)
                })
            }
            _ => TypedExpr::scalar(self.of_word(to, e)),
        }
    }

    /// The implementation `sym` of the arithmetic interface `class` for the number type
    /// `ty_name`.
    pub(super) fn emit_builtin_number(&mut self, class: &str, ty_name: &str, sym: &str) {
        let t = self.tables.clone();
        let (Some(info), Some(ty)) = (t.ifaces.get(class).cloned(), Prim::named(ty_name)) else {
            return;
        };
        let mut fields = Vec::new();
        for sup in &info.iface.supers {
            fields.push(self.lower_dict_expr(&Dict::Instance {
                symbol: format!("__bi_{}_{ty_name}", sup.iface),
                args: Vec::new(),
            }));
        }
        for (i, (method, _)) in info.iface.methods.iter().enumerate() {
            let (x, y) = (|| var("_x"), || var("_y"));
            let (params, body) = match method.as_str() {
                "fromInteger" => {
                    let cast =
                        self.lower_cast(TypedExpr::scalar(x()), Some(Prim::Integer), Some(ty));
                    (vec!["_x"], cast.expr)
                }
                "negate" => (vec!["_x"], self.negate(ty, x())),
                "abs" => (vec!["_x"], self.absolute(ty, x())),
                "recip" => (vec!["_x"], p2(P::FDiv, float_lit(1.0), x())),
                op => (vec!["_x", "_y"], self.arithmetic(op, ty, x(), y())),
            };
            let name = format!("{sym}__{i}");
            self.funcs
                .push(simple_fn(&name, false, names(&params), body));
            fields.push(closure(name, Vec::new()));
        }
        let dict = make_con(info.tag, info.ctor_sym, fields);
        self.funcs.push(simple_fn(sym, true, Vec::new(), dict));
    }

    /// The implementation `sym` of `Range` for the type `ty_name`, by the definitions of
    /// `Prelude.Types`.
    pub(super) fn emit_builtin_range(&mut self, ty_name: &str, sym: &str) {
        let t = self.tables.clone();
        let (Some(info), Some(ty)) = (t.ifaces.get("Range").cloned(), Prim::named(ty_name)) else {
            return;
        };
        // The characters are counted as `Int`.
        let n = if ty == Prim::Char {
            Prim::named("Int").expect("`Int` is a number")
        } else {
            ty
        };
        let nil = make_con(self.ctors.get_or_register("Nil", 0), "Nil", Vec::new());
        let cons = self.ctors.get_or_register("Cons", 2);
        let element = |ctx: &mut Self| match ty {
            Prim::Char => {
                ctx.lower_cast(TypedExpr::scalar(var("_n")), Some(n), Some(Prim::Char))
                    .expr
            }
            _ => var("_n"),
        };
        // `takeUntil` and `takeBefore` of the numbers from `_n` by the step `_d`.
        let mut walks = Vec::new();
        for (until, up) in [(true, true), (true, false), (false, true), (false, false)] {
            let f = format!(
                "{sym}__{}{}",
                ["before", "until"][usize::from(until)],
                ["down", "up"][usize::from(up)]
            );
            let end = match (until, up) {
                (true, true) => ">=",
                (true, false) => "<=",
                (false, true) => ">",
                (false, false) => "<",
            };
            let ended = self.compare(end, Some(n), var("_n"), var("_end"));
            let next = match up {
                true => self.arithmetic("+", n, var("_n"), var("_d")),
                false => self.difference(n, var("_n"), var("_d")),
            };
            let rest = app(&f, vec![next, var("_end"), var("_d")]);
            let mut item = |tail| {
                let head = element(self);
                make_con(cons, "Cons", vec![head, tail])
            };
            let body = if until {
                let last = item(nil.clone());
                if_else(ended, last, item(rest))
            } else {
                let more = item(rest);
                if_else(ended, nil.clone(), more)
            };
            self.funcs
                .push(simple_fn(&f, false, names(&["_n", "_end", "_d"]), body));
            walks.push(f);
        }
        let one = || literal(n, false, vec![1]);
        let (x, y, z) = (|| var("_n"), || var("_y"), || var("_z"));
        let single = make_con(cons, "Cons", vec![element(self), nil.clone()]);
        let compared = |ctx: &mut Self, a, b, below, same, above| {
            let (av, bv) = (ctx.fresh.fresh("_a"), ctx.fresh.fresh("_b"));
            let lt = ctx.compare("<", Some(n), var(&av), var(&bv));
            let eq = ctx.compare("==", Some(n), var(&av), var(&bv));
            let body = if_else(lt, below, if_else(eq, same, above));
            let_in(&av, a, let_in(&bv, b, body))
        };
        let walk = |until: bool, up: bool, end, d| {
            let i = usize::from(!until) * 2 + usize::from(!up);
            app(&walks[i], vec![x(), end, d])
        };
        let from_to = compared(
            self,
            x(),
            y(),
            walk(true, true, y(), one()),
            single.clone(),
            walk(true, false, y(), one()),
        );
        let up_step = self.difference(n, y(), x());
        let down_step = self.difference(n, x(), y());
        let (up, down) = (
            walk(false, true, z(), up_step),
            walk(false, false, z(), down_step),
        );
        let from_then_to = if n == Prim::Nat {
            let reached = self.compare(">=", Some(n), z(), x());
            let only = self.compare("==", Some(n), x(), z());
            compared(
                self,
                x(),
                y(),
                if_else(reached, up, nil.clone()),
                if_else(only, single, nil),
                down,
            )
        } else {
            let (from_x, from_y) = (self.difference(n, z(), x()), self.difference(n, z(), y()));
            let same = and(
                self.compare("==", Some(n), x(), y()),
                self.compare("==", Some(n), y(), z()),
            );
            compared(self, from_x, from_y, down, if_else(same, single, nil), up)
        };
        let mut fields = Vec::new();
        for (method, params, body) in [
            ("rangeFromTo", &["_n", "_y"][..], from_to),
            ("rangeFromThenTo", &["_n", "_y", "_z"], from_then_to),
        ] {
            let f = format!("{sym}__{method}");
            self.funcs.push(simple_fn(&f, false, names(params), body));
            fields.push(closure(f, Vec::new()));
        }
        for (method, params) in [("rangeFrom", &["_n"][..]), ("rangeFromThen", &["_n", "_y"])] {
            let f = format!("{sym}__{method}");
            let message = format!("`{method}` has no lowering: `Stream` is not supported");
            let body = mimoid_lang_common::ir::unsupported(&mut self.fresh, &message);
            self.funcs.push(simple_fn(&f, false, names(params), body));
            fields.push(closure(f, Vec::new()));
        }
        let dict = make_con(info.tag, info.ctor_sym, fields);
        self.funcs.push(simple_fn(sym, true, Vec::new(), dict));
    }

    /// `x - y`, where the difference of two `Nat` is not below zero.
    fn difference(&mut self, ty: Prim, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
        match ty {
            Prim::Nat => self.nat_minus(x, y),
            _ => self.arithmetic("-", ty, x, y),
        }
    }

    /// The amount `n` of a shift as a 64-bit integer, or `None` when its type is not one.
    pub(super) fn shift_amount(&mut self, ty: Amount, n: FrontendExpr) -> Option<FrontendExpr> {
        Some(match ty {
            Amount::Number(ty) if ty.is_exact() => exact::raw(n),
            Amount::Number(Prim::Fixed { .. }) => n,
            Amount::Fin => {
                let name = self.gen_sym("_rt_fin_to_int");
                if self.rt_emitted.borrow_mut().insert(name.clone()) {
                    let more = app(&name, vec![var("m"), p2(P::Add, var("k"), int(1))]);
                    let alts = [("FZ", names(&[]), var("k")), ("FS", names(&["m"]), more)].map(
                        |(ctor, bindings, body)| FrontendAlt {
                            tag: self.ctors.get_or_register(ctor, bindings.len()),
                            ctor_name: ctor.to_owned(),
                            bindings,
                            body,
                        },
                    );
                    let body = case_expr(var("n"), alts.into(), None);
                    self.funcs
                        .push(simple_fn(&name, false, names(&["n", "k"]), body));
                }
                app(name, vec![n, int(0)])
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0312_i2_digits_become_words() {
        assert_eq!(words("18446744073709551616", 10), Some(vec![0, 1]));
        assert_eq!(words("ffffffffffffffff", 16), Some(vec![u64::MAX]));
        assert_eq!(words("102", 2), None);
        assert_eq!(words("", 10), None);
    }
}
