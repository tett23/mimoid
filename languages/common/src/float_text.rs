//! The text of a `float64` in the notations which the frontends print (ADR 0303): the shortest
//! digits that read back as the value, a number of significant digits, or a number of decimals.
//!
//! A number of digits is rounded from the exact value, and a tie goes to the even digit.

use crate::exact::{builtin, cmp, lit, mul, quot, rem, tag_fit};
use crate::ir::{
    Fresh, app, bind, bool_lit, case_expr, float_lit, if_else, int, let_in, make_con, p1, p2, prim,
    simple_fn, str_lit, var,
};
use crate::shortest::{self, Precision};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, FrontendFunc, PrimOp as P};

/// How a language writes the digits `0.ds * 10^k` of a number.
#[derive(Debug, Clone, Copy)]
pub struct Notation<'a> {
    /// The least and the greatest `k` written without an exponent.
    pub fixed: (i64, i64),
    /// What follows a whole number written without an exponent, `.0` or nothing.
    pub whole: &'a str,
    /// What follows a single digit before an exponent, `.0` or nothing.
    pub lone: &'a str,
    /// What precedes the digits of an exponent that is not negative, and of a negative one.
    pub exponent: (&'a str, &'a str),
    /// The least number of the digits of an exponent.
    pub exponent_digits: i64,
    /// The names of the values that are not finite. The name of the infinity follows a `-`.
    pub nan: &'a str,
    pub infinity: &'a str,
}

/// The runtime functions of the texts, whose names begin with `name`. `pair` is the constructor
/// of two fields that they return digits in.
#[derive(Debug, Clone)]
pub struct FloatText<'a> {
    pub name: String,
    pub pair: (u32, &'a str),
}

fn concat(parts: Vec<FrontendExpr>) -> FrontendExpr {
    parts
        .into_iter()
        .reduce(|a, b| p2(P::Append, a, b))
        .unwrap_or_else(|| str_lit(""))
}

fn slice(s: &str, from: FrontendExpr, len: FrontendExpr) -> FrontendExpr {
    prim(P::StrSlice, vec![var(s), from, len])
}

fn positive_part(n: FrontendExpr) -> FrontendExpr {
    if_else(p2(P::Gt, n.clone(), int(0)), n, int(0))
}

fn minus(n: FrontendExpr) -> FrontendExpr {
    p2(P::Sub, int(0), n)
}

/// `|d| * 10^n` as the quotient of two exact integers, for the variables `d` and `n`.
fn ratio(f: &mut Fresh, body: impl FnOnce(&mut Fresh, &str, &str) -> FrontendExpr) -> FrontendExpr {
    let pow = |b: i128, n: FrontendExpr| builtin("pow", vec![lit(b), tag_fit(n)]);
    let biased = p2(
        P::BitAnd,
        p2(P::AShr, p1(P::FloatToBits, var("d")), int(52)),
        int(0x7ff),
    );
    // The exponent of a subnormal value is that of the least normal one.
    let e = bind(f, biased, |_, b| {
        if_else(
            p2(P::Eq, var(b), int(0)),
            int(-1074),
            p2(P::Sub, var(b), int(1075)),
        )
    });
    let m = shortest::significand(f, "d");
    bind(f, e, |f, e| {
        let num = mul(f, tag_fit(m), pow(2, positive_part(var(e))));
        let num = mul(f, num, pow(10, positive_part(var("n"))));
        let den = pow(2, positive_part(minus(var(e))));
        let den = mul(f, den, pow(10, positive_part(minus(var("n")))));
        bind(f, num, |f, num| bind(f, den, |f, den| body(f, num, den)))
    })
}

impl FloatText<'_> {
    fn sym(&self, part: &str) -> String {
        format!("{}__{part}", self.name)
    }

    fn pair_of(&self, digits: FrontendExpr, k: FrontendExpr) -> FrontendExpr {
        make_con(self.pair.0, self.pair.1, vec![digits, k])
    }

    /// `body` with `ds` and `k` bound to the fields of the pair `e`.
    fn with_digits(&self, e: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
        let alt = FrontendAlt {
            tag: self.pair.0,
            ctor_name: self.pair.1.to_owned(),
            bindings: vec!["ds".to_owned(), "k".to_owned()],
            body,
        };
        case_expr(e, vec![alt], None)
    }

    /// The runtime functions, to be defined once.
    #[must_use]
    pub fn functions(&self, f: &mut Fresh) -> Vec<FrontendFunc> {
        self.functions_of(f, Precision::Double)
    }

    /// The runtime functions for numbers of `precision`.
    #[must_use]
    pub fn functions_of(&self, f: &mut Fresh, precision: Precision) -> Vec<FrontendFunc> {
        let name = self.sym("shortest");
        let mut funcs = shortest::functions_of(f, &name, self.pair, precision);
        let mut define = |part: &str, params: &[&str], body: FrontendExpr| {
            let params = params.iter().map(|p| (*p).to_owned()).collect();
            funcs.push(simple_fn(self.sym(part), false, params, body));
        };
        // `acc` followed by `n` zeros.
        let again = vec![
            p2(P::Sub, var("n"), int(1)),
            p2(P::Append, var("acc"), str_lit("0")),
        ];
        let zeros = if_else(
            p2(P::Le, var("n"), int(0)),
            var("acc"),
            app(self.sym("zeros"), again),
        );
        define("zeros", &["n", "acc"], zeros);
        // `s` after the zeros that make it `w` digits long.
        let missing = p2(P::Sub, var("w"), p1(P::StrLen, var("s")));
        let padded = p2(P::Append, self.zeros(missing, str_lit("")), var("s"));
        define("padded", &["s", "w"], padded);
        // The digits of `|d| * 10^n`, rounded to a whole number.
        let rounded = ratio(f, |f, num, den| {
            let halves = mul(f, rem(var(num), var(den)), lit(2));
            bind(f, quot(var(num), var(den)), |f, q| {
                bind(f, halves, |f, r| {
                    let odd = {
                        let last = rem(var(q), lit(2));
                        cmp(f, P::Eq, last, lit(1))
                    };
                    let tie = cmp(f, P::Eq, var(r), var(den));
                    let above = cmp(f, P::Gt, var(r), var(den));
                    let up = if_else(above, bool_lit(true), if_else(tie, odd, bool_lit(false)));
                    let next = crate::exact::add(f, var(q), lit(1));
                    builtin("to_decimal", vec![if_else(up, next, var(q))])
                })
            })
        });
        define("rounded", &["d", "n"], rounded);
        // Whether `|d| * 10^n < 1`.
        let below = ratio(f, |f, num, den| cmp(f, P::Lt, var(num), var(den)));
        define("below", &["d", "n"], below);
        // The pair of the `p` digits of `d` and its `k`. The shortest digits may be rounded up to
        // a power of ten above `|d|`, whose `k` is one too great.
        let significant = {
            let exact_k = if_else(
                app(
                    self.sym("below"),
                    vec![var("d"), p2(P::Sub, int(1), var("k"))],
                ),
                p2(P::Sub, var("k"), int(1)),
                var("k"),
            );
            let digits = app(
                self.sym("rounded"),
                vec![var("d"), p2(P::Sub, var("p"), var("j"))],
            );
            let carried = self.pair_of(slice("t", int(0), var("p")), p2(P::Add, var("j"), int(1)));
            let fits = p2(P::Le, p1(P::StrLen, var("t")), var("p"));
            let result = if_else(fits, self.pair_of(var("t"), var("j")), carried);
            let nonzero = let_in("j", exact_k, let_in("t", digits, result));
            if_else(
                p2(P::FEq, var("d"), float_lit(0.0)),
                self.pair_of(self.zeros(var("p"), str_lit("")), int(1)),
                self.with_digits(app(self.sym("shortest"), vec![var("d")]), nonzero),
            )
        };
        define("significant", &["d", "p"], significant);
        // The first `n` digits of `ds` without the zeros at the end, but at least one digit.
        let last = p2(P::Sub, var("n"), int(1));
        let more = if_else(
            p2(P::Gt, var("n"), int(1)),
            p2(
                P::Eq,
                p2(P::StrByteAt, var("ds"), last.clone()),
                int(i64::from(b'0')),
            ),
            bool_lit(false),
        );
        let trimmed = if_else(
            more,
            app(self.sym("trimmed"), vec![var("ds"), last]),
            slice("ds", int(0), var("n")),
        );
        define("trimmed", &["ds", "n"], trimmed);
        define(
            "layout",
            &[
                "ds", "k", "lo", "hi", "whole", "lone", "up", "down", "width",
            ],
            self.layout_body(),
        );
        // `|d|` with `p` decimals.
        let split = {
            let len = p2(P::Sub, p1(P::StrLen, var("t")), var("p"));
            let head = slice("t", int(0), len.clone());
            let_in(
                "t",
                app(
                    self.sym("padded"),
                    vec![var("s"), p2(P::Add, var("p"), int(1))],
                ),
                concat(vec![head, str_lit("."), slice("t", len, var("p"))]),
            )
        };
        let decimals = let_in(
            "s",
            app(self.sym("rounded"), vec![var("d"), var("p")]),
            if_else(p2(P::Eq, var("p"), int(0)), var("s"), split),
        );
        define("decimals", &["d", "p"], decimals);
        funcs
    }

    fn zeros(&self, n: FrontendExpr, acc: FrontendExpr) -> FrontendExpr {
        app(self.sym("zeros"), vec![n, acc])
    }

    fn layout_body(&self) -> FrontendExpr {
        let small = concat(vec![
            str_lit("0."),
            self.zeros(minus(var("k")), str_lit("")),
            var("ds"),
        ]);
        let whole = p2(
            P::Append,
            self.zeros(p2(P::Sub, var("k"), var("n")), var("ds")),
            var("whole"),
        );
        let mixed = concat(vec![
            slice("ds", int(0), var("k")),
            str_lit("."),
            slice("ds", var("k"), p2(P::Sub, var("n"), var("k"))),
        ]);
        let fixed = if_else(
            p2(P::Le, var("k"), int(0)),
            small,
            if_else(p2(P::Ge, var("k"), var("n")), whole, mixed),
        );
        let fraction = if_else(
            p2(P::Gt, var("n"), int(1)),
            p2(
                P::Append,
                str_lit("."),
                slice("ds", int(1), p2(P::Sub, var("n"), int(1))),
            ),
            var("lone"),
        );
        let exponent = |mark: &str, x: FrontendExpr| {
            let digits = app(self.sym("padded"), vec![p1(P::IntToStr, x), var("width")]);
            p2(P::Append, var(mark), digits)
        };
        let scientific = concat(vec![
            slice("ds", int(0), int(1)),
            fraction,
            if_else(
                p2(P::Ge, var("k"), int(1)),
                exponent("up", p2(P::Sub, var("k"), int(1))),
                exponent("down", p2(P::Sub, int(1), var("k"))),
            ),
        ]);
        let in_range = if_else(
            p2(P::Ge, var("k"), var("lo")),
            p2(P::Le, var("k"), var("hi")),
            bool_lit(false),
        );
        let_in(
            "n",
            p1(P::StrLen, var("ds")),
            if_else(in_range, fixed, scientific),
        )
    }

    fn layout(&self, ds: FrontendExpr, hi: FrontendExpr, to: &Notation<'_>) -> FrontendExpr {
        app(
            self.sym("layout"),
            vec![
                ds,
                var("k"),
                int(to.fixed.0),
                hi,
                str_lit(to.whole),
                str_lit(to.lone),
                str_lit(to.exponent.0),
                str_lit(to.exponent.1),
                int(to.exponent_digits),
            ],
        )
    }

    fn trimmed(&self) -> FrontendExpr {
        app(
            self.sym("trimmed"),
            vec![var("ds"), p1(P::StrLen, var("ds"))],
        )
    }

    /// The shortest digits of the variable `d` that read back as it. With `least` greater than
    /// one, the `least` digits nearest to a value that has fewer, as in Java.
    #[must_use]
    pub fn shortest(&self, d: &str, least: i64, to: &Notation<'_>) -> FrontendExpr {
        let hi = || int(to.fixed.1);
        let text = self.layout(var("ds"), hi(), to);
        let text = if least > 1 {
            let nearest = app(self.sym("significant"), vec![var(d), int(least)]);
            if_else(
                p2(P::Lt, p1(P::StrLen, var("ds")), int(least)),
                self.with_digits(nearest, self.layout(self.trimmed(), hi(), to)),
                text,
            )
        } else {
            text
        };
        let nonzero = self.with_digits(app(self.sym("shortest"), vec![var(d)]), text);
        let zero = let_in("k", int(1), self.layout(str_lit("0"), hi(), to));
        let finite = if_else(p2(P::FEq, var(d), float_lit(0.0)), zero, nonzero);
        signed(d, finite, to.nan, to.infinity)
    }

    /// The variable `d` in at most `p >= 1` significant digits, without the zeros at the end, as
    /// `%g` of C. `p` replaces the greatest `k` without an exponent of `to`.
    #[must_use]
    pub fn general(&self, d: &str, p: &str, to: &Notation<'_>) -> FrontendExpr {
        let digits = app(self.sym("significant"), vec![var(d), var(p)]);
        let text = self.layout(self.trimmed(), var(p), to);
        signed(d, self.with_digits(digits, text), to.nan, to.infinity)
    }

    /// The variable `d` with one digit before the point, `p` after it, and an exponent.
    #[must_use]
    pub fn exponential(&self, d: &str, p: &str, to: &Notation<'_>) -> FrontendExpr {
        let count = p2(P::Add, var(p), int(1));
        let digits = app(self.sym("significant"), vec![var(d), count]);
        let to = Notation {
            fixed: (i64::MAX, 0),
            ..*to
        };
        let text = self.layout(var("ds"), int(to.fixed.1), &to);
        signed(d, self.with_digits(digits, text), to.nan, to.infinity)
    }

    /// The variable `d` with `p` decimals.
    #[must_use]
    pub fn decimals(&self, d: &str, p: &str, nan: &str, infinity: &str) -> FrontendExpr {
        let text = app(self.sym("decimals"), vec![var(d), var(p)]);
        signed(d, text, nan, infinity)
    }
}

/// `text` of `|d|` after the sign of `d`, or the name of a `d` that is not finite.
fn signed(d: &str, text: FrontendExpr, nan: &str, infinity: &str) -> FrontendExpr {
    let negative = p2(P::Lt, p1(P::FloatToBits, var(d)), int(0));
    let magnitude = if_else(
        p2(P::FEq, p2(P::FSub, var(d), var(d)), float_lit(0.0)),
        text,
        str_lit(infinity),
    );
    if_else(
        p2(P::FEq, var(d), var(d)),
        p2(
            P::Append,
            if_else(negative, str_lit("-"), str_lit("")),
            magnitude,
        ),
        str_lit(nan),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::assert_e2e_wasm_and_native;
    use crate::ir::{CtorRegistry, make_mimoid_entry, make_module, rt_putstr, unit};

    /// `Double.toString` of Java, which Scala prints.
    const JAVA: Notation<'_> = Notation {
        fixed: (-2, 7),
        whole: ".0",
        lone: ".0",
        exponent: ("E", "E-"),
        exponent_digits: 1,
        nan: "NaN",
        infinity: "Infinity",
    };

    #[test]
    fn adr0303_i2_shortest_digits_in_the_notation_of_java() {
        let rows = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (4.5, "4.5"),
            (-100.0, "-100.0"),
            (0.001, "0.001"),
            (1e-4, "1.0E-4"),
            (1.25e-5, "1.25E-5"),
            (9_999_999.0, "9999999.0"),
            (1e7, "1.0E7"),
            (1e23, "1.0E23"),
            (2e-3, "0.002"),
            (0.1 + 0.2, "0.30000000000000004"),
            (5e-324, "4.9E-324"),
            (f64::MAX, "1.7976931348623157E308"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
        ];
        let mut fresh = Fresh::with_prefix("t");
        let texts = FloatText {
            name: "float".to_owned(),
            pair: (100, "Pair"),
        };
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Pair", 100, 2);
        let mut funcs = texts.functions(&mut fresh);
        funcs.push(simple_fn(
            "show",
            false,
            vec!["d".to_owned()],
            texts.shortest("d", 2, &JAVA),
        ));
        let expected: String = rows.iter().map(|(_, text)| format!("{text}\n")).collect();
        let body = rows.iter().rev().fold(unit(), |rest, (value, _)| {
            let line = p2(
                P::Append,
                app("show", vec![float_lit(*value)]),
                str_lit("\n"),
            );
            let_in(fresh.fresh("_print"), rt_putstr(line), rest)
        });
        funcs.push(simple_fn("test_main", true, Vec::new(), body));
        funcs.push(make_mimoid_entry("test_main"));
        assert_e2e_wasm_and_native(&[make_module("text", ctors, funcs)], &expected);
    }
}
