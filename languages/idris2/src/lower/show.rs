//! The `show` of the primitive types, lists, pairs and `()`, as Idris 2 prints them, and `cast`
//! between the primitive types.

use super::check::Prim;
use super::{LowerCtx, TAG_CONS, TAG_NIL, TAG_TUPLE2, TypedExpr};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{
    and, app, bind, bool_lit, call_closure, case_expr, float_lit, if_else, int, let_in, p1, p2,
    prim, simple_fn, str_lit, var,
};
use mimoid_lang_common::{read_number, shortest};

/// The names of the control characters in the notation of Idris 2, without `\DEL`.
const CONTROLS: [&str; 32] = [
    "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "a", "b", "t", "n", "v", "f", "r", "SO", "SI",
    "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM", "SUB", "ESC", "FS", "GS",
    "RS", "US",
];

fn concat(parts: Vec<FrontendExpr>) -> FrontendExpr {
    parts
        .into_iter()
        .reduce(|a, b| p2(P::Append, a, b))
        .unwrap_or_else(|| str_lit(""))
}

fn slice(s: &str, from: FrontendExpr, len: FrontendExpr) -> FrontendExpr {
    prim(P::StrSlice, vec![var(s), from, len])
}

fn or(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(true), y)
}

fn between(x: &str, lo: i64, hi: i64) -> FrontendExpr {
    and(p2(P::Ge, var(x), int(lo)), p2(P::Le, var(x), int(hi)))
}

fn params(ps: &[&str]) -> Vec<String> {
    ps.iter().map(|p| (*p).to_owned()).collect()
}

fn alt(tag: u32, name: &str, bindings: &[&str], body: FrontendExpr) -> FrontendAlt {
    FrontendAlt {
        tag,
        ctor_name: name.to_owned(),
        bindings: params(bindings),
        body,
    }
}

impl LowerCtx {
    /// The text of a value whose `Show` the checker could not find.
    pub(super) fn show_untyped(&mut self, x: TypedExpr) -> FrontendExpr {
        if x.is_str {
            self.show_string(x.expr)
        } else if x.is_float {
            self.show_double(x.expr)
        } else {
            p1(P::IntToStr, x.expr)
        }
    }

    /// `cast` from the type `from` to the type `to`.
    pub(super) fn lower_cast(
        &mut self,
        x: TypedExpr,
        from: Option<Prim>,
        to: Option<Prim>,
    ) -> TypedExpr {
        let integer = matches!(from, Some(Prim::Integer | Prim::Nat | Prim::Char));
        match to {
            Some(Prim::Double) if x.is_float => x,
            Some(Prim::Double) if x.is_str => TypedExpr::float(self.read_number(x.expr, true)),
            Some(Prim::Double) if integer => TypedExpr::float(p1(P::IntToFloat, x.expr)),
            Some(Prim::String) if x.is_float => TypedExpr::text(self.show_double(x.expr)),
            Some(Prim::String) if from == Some(Prim::Char) => {
                TypedExpr::text(p1(P::CharToStr, x.expr))
            }
            Some(Prim::String) if integer => TypedExpr::text(p1(P::IntToStr, x.expr)),
            Some(Prim::String) => TypedExpr::text(x.expr),
            Some(Prim::Integer | Prim::Nat) if x.is_str => {
                let n = self.read_number(x.expr, false);
                self.natural_if(to, n)
            }
            _ if x.is_float => self.natural_if(to, p1(P::FloatToInt, x.expr)),
            Some(Prim::Nat) if from != Some(Prim::Nat) => self.natural_if(to, x.expr),
            _ => x,
        }
    }

    /// The integer `n`, or zero for a negative one of type `Nat`.
    fn natural_if(&mut self, to: Option<Prim>, n: FrontendExpr) -> TypedExpr {
        TypedExpr::scalar(if to == Some(Prim::Nat) {
            bind(&mut self.fresh, n, |_, n| {
                if_else(p2(P::Lt, var(n), int(0)), int(0), var(n))
            })
        } else {
            n
        })
    }

    /// The number that the string `s` writes, as a `Double` or as an integer without the
    /// fraction, and zero when `s` is not a number.
    fn read_number(&mut self, s: FrontendExpr, double: bool) -> FrontendExpr {
        let read = self.gen_sym("_rt_read_number");
        let name = self.gen_sym(if double {
            "_rt_read_double"
        } else {
            "_rt_read_integer"
        });
        if self.rt_emitted.borrow_mut().insert(read.clone()) {
            let fns = read_number::functions(&mut self.fresh, &read, (TAG_TUPLE2, "_Tuple2"));
            self.funcs.extend(fns);
        }
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let (exact, float) = if double {
                let magnitude = |n| app(format!("{read}__ratio"), vec![n, var("d")]);
                let minus = mimoid_lang_common::exact::sub(
                    &mut self.fresh,
                    mimoid_lang_common::exact::lit(0),
                    var("n"),
                );
                let exact = if_else(
                    p2(P::Lt, var("n"), mimoid_lang_common::exact::lit(0)),
                    p1(P::FNeg, magnitude(minus)),
                    magnitude(var("n")),
                );
                (exact, var("x"))
            } else {
                let whole = mimoid_lang_common::exact::quot(var("n"), var("d"));
                let exact = read_number::low_word(&mut self.fresh, whole);
                (exact, p1(P::FloatToInt, var("x")))
            };
            let exact = case_expr(
                var("x"),
                vec![alt(TAG_TUPLE2, "_Tuple2", &["n", "d"], exact)],
                None,
            );
            let body = if_else(p2(P::Eq, var("kind"), int(0)), exact, float);
            let body = case_expr(
                app(&read, vec![var("s")]),
                vec![alt(TAG_TUPLE2, "_Tuple2", &["kind", "x"], body)],
                None,
            );
            self.funcs
                .push(simple_fn(&name, false, params(&["s"]), body));
        }
        app(name, vec![s])
    }

    /// `show` of a `Double`: the notation of `number->string` of Chez Scheme.
    pub(super) fn show_double(&mut self, d: FrontendExpr) -> FrontendExpr {
        let name = self.gen_sym("_rt_show_double");
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let digits = self.gen_sym("_rt_double_digits");
            let helpers = shortest::functions(&mut self.fresh, &digits, (TAG_TUPLE2, "_Tuple2"));
            self.funcs.extend(helpers);
            let zeros = self.gen_sym("_rt_zeros");
            self.funcs.push(simple_fn(
                &zeros,
                false,
                params(&["n", "acc"]),
                if_else(
                    p2(P::Le, var("n"), int(0)),
                    var("acc"),
                    app(
                        &zeros,
                        vec![
                            p2(P::Sub, var("n"), int(1)),
                            p2(P::Append, var("acc"), str_lit("0")),
                        ],
                    ),
                ),
            ));
            // The value is `0.ds * 10^k`, and `n` is the number of the digits `ds`.
            let small = concat(vec![
                str_lit("0."),
                app(&zeros, vec![p2(P::Sub, int(0), var("k")), str_lit("")]),
                var("ds"),
            ]);
            let whole = concat(vec![
                app(&zeros, vec![p2(P::Sub, var("k"), var("n")), var("ds")]),
                str_lit(".0"),
            ]);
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
                str_lit(""),
            );
            let scientific = concat(vec![
                slice("ds", int(0), int(1)),
                fraction,
                str_lit("e"),
                p1(P::IntToStr, p2(P::Sub, var("k"), int(1))),
            ]);
            let text = if_else(between("k", -2, 10), fixed, scientific);
            let text = let_in("n", p1(P::StrLen, var("ds")), text);
            let text = case_expr(
                app(&digits, vec![var("d")]),
                vec![alt(TAG_TUPLE2, "_Tuple2", &["ds", "k"], text)],
                None,
            );
            // A subnormal value is followed by the number of its significant bits.
            let m = shortest::significand(&mut self.fresh, "d");
            let precision = bind(&mut self.fresh, m, |_, m| {
                if_else(
                    p2(P::Lt, var(m), int(1 << 52)),
                    p2(
                        P::Append,
                        str_lit("|"),
                        p1(
                            P::IntToStr,
                            mimoid_lang_common::exact::bit_length(
                                mimoid_lang_common::exact::tag_fit(var(m)),
                            ),
                        ),
                    ),
                    str_lit(""),
                )
            });
            let negative = p2(P::Lt, p1(P::FloatToBits, var("d")), int(0));
            let sign = if_else(negative, str_lit("-"), str_lit(""));
            let finite = concat(vec![
                sign.clone(),
                if_else(
                    p2(P::FEq, var("d"), float_lit(0.0)),
                    str_lit("0.0"),
                    p2(P::Append, text, precision),
                ),
            ]);
            let body = if_else(
                p2(P::FEq, p2(P::FSub, var("d"), var("d")), float_lit(0.0)),
                finite,
                if_else(
                    p2(P::FEq, var("d"), var("d")),
                    if_else(
                        p2(P::FLt, var("d"), float_lit(0.0)),
                        str_lit("-inf.0"),
                        str_lit("+inf.0"),
                    ),
                    str_lit("+nan.0"),
                ),
            );
            self.funcs
                .push(simple_fn(&name, false, params(&["d"]), body));
        }
        app(name, vec![d])
    }

    /// The function of the escape of the code point `c` before the character `next`.
    fn escape_fn(&mut self) -> String {
        let name = self.gen_sym("_rt_show_escape");
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let guard = |c: FrontendExpr| if_else(c, str_lit("\\&"), str_lit(""));
            let decimal = concat(vec![
                str_lit("\\"),
                p1(P::IntToStr, var("c")),
                guard(between("next", 48, 57)),
            ]);
            let mut body = if_else(
                p2(P::Eq, var("c"), int(127)),
                str_lit("\\DEL"),
                if_else(
                    p2(P::Lt, var("c"), int(127)),
                    p2(P::Append, str_lit("\\"), p1(P::CharToStr, var("c"))),
                    decimal,
                ),
            );
            for (i, control) in CONTROLS.iter().enumerate().rev() {
                let mut text = str_lit(format!("\\{control}"));
                if *control == "SO" {
                    text = p2(P::Append, text, guard(p2(P::Eq, var("next"), int(72))));
                }
                let code = i64::try_from(i).expect("a small index");
                body = if_else(p2(P::Eq, var("c"), int(code)), text, body);
            }
            self.funcs
                .push(simple_fn(&name, false, params(&["c", "next"]), body));
        }
        name
    }

    /// `show` of a `String`.
    pub(super) fn show_string(&mut self, s: FrontendExpr) -> FrontendExpr {
        let name = self.gen_sym("_rt_show_string");
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let escape = self.escape_fn();
            let byte = |i: FrontendExpr| p2(P::StrByteAt, var("s"), i);
            let at = |n: i64| p2(P::Add, var("i"), int(n));
            let low = |n: i64| p2(P::BitAnd, byte(at(n)), int(63));
            let join =
                |hi: FrontendExpr, lo: FrontendExpr| p2(P::BitOr, p2(P::Shl, hi, int(6)), lo);
            let lead = |mask: i64| p2(P::BitAnd, var("c"), int(mask));
            let below = |n: i64| p2(P::Lt, var("c"), int(n));
            // The code point of the UTF-8 sequence that starts with `c`, and its length.
            let code = if_else(
                below(0x80),
                var("c"),
                if_else(
                    below(0xe0),
                    join(lead(0x1f), low(1)),
                    if_else(
                        below(0xf0),
                        join(join(lead(0x0f), low(1)), low(2)),
                        join(join(join(lead(0x07), low(1)), low(2)), low(3)),
                    ),
                ),
            );
            let len = if_else(
                below(0x80),
                int(1),
                if_else(below(0xe0), int(2), if_else(below(0xf0), int(3), int(4))),
            );
            let next = if_else(p2(P::Lt, var("j"), var("n")), byte(var("j")), int(0));
            let run = slice("s", var("start"), p2(P::Sub, var("i"), var("start")));
            let step = |i: FrontendExpr, start: FrontendExpr, acc: FrontendExpr| {
                app(&name, vec![var("s"), var("n"), i, start, acc])
            };
            let escaped = let_in(
                "j",
                p2(P::Add, var("i"), len),
                step(
                    var("j"),
                    var("j"),
                    concat(vec![
                        var("acc"),
                        run.clone(),
                        app(&escape, vec![code, next]),
                    ]),
                ),
            );
            let special = or(p2(P::Eq, var("c"), int(34)), p2(P::Eq, var("c"), int(92)));
            let plain = and(
                between("c", 32, 126),
                if_else(special, bool_lit(false), bool_lit(true)),
            );
            let body = if_else(
                p2(P::Ge, var("i"), var("n")),
                concat(vec![var("acc"), run, str_lit("\"")]),
                let_in(
                    "c",
                    byte(var("i")),
                    if_else(plain, step(at(1), var("start"), var("acc")), escaped),
                ),
            );
            self.funcs.push(simple_fn(
                &name,
                false,
                params(&["s", "n", "i", "start", "acc"]),
                body,
            ));
        }
        bind(&mut self.fresh, s, |_, s| {
            app(
                name,
                vec![var(s), p1(P::StrLen, var(s)), int(0), int(0), str_lit("\"")],
            )
        })
    }

    /// `show` of a `Char`.
    pub(super) fn show_char(&mut self, c: &str) -> FrontendExpr {
        let escape = self.escape_fn();
        let special = or(p2(P::Eq, var(c), int(39)), p2(P::Eq, var(c), int(92)));
        let plain = and(
            between(c, 32, 126),
            if_else(special, bool_lit(false), bool_lit(true)),
        );
        concat(vec![
            str_lit("'"),
            if_else(
                plain,
                p1(P::CharToStr, var(c)),
                app(escape, vec![var(c), int(0)]),
            ),
            str_lit("'"),
        ])
    }

    /// The text `text` of a value that needs parentheses at the precedence `prec` of an
    /// argument.
    pub(super) fn show_parens(&mut self, prec: &str, text: FrontendExpr) -> FrontendExpr {
        let parens = concat(vec![str_lit("("), text.clone(), str_lit(")")]);
        let tag = self.ctors.get_or_register("App", 0);
        case_expr(var(prec), vec![alt(tag, "App", &[], parens)], Some(text))
    }

    /// The text `text` of a number at the precedence `prec`: a negative one is in parentheses
    /// where an argument or the operand of a minus sign is.
    pub(super) fn show_number(&mut self, prec: &str, text: FrontendExpr) -> FrontendExpr {
        let tags = ["App", "PrefixMinus"].map(|n| (self.ctors.get_or_register(n, 0), n));
        bind(&mut self.fresh, text, |_, t| {
            let parens = concat(vec![str_lit("("), var(t), str_lit(")")]);
            if_else(
                p2(P::Eq, p2(P::StrByteAt, var(t), int(0)), int(45)),
                case_expr(
                    var(prec),
                    tags.iter()
                        .map(|(tag, n)| alt(*tag, n, &[], parens.clone()))
                        .collect(),
                    Some(var(t)),
                ),
                var(t),
            )
        })
    }

    /// `show` of the list `x` with the `show` closure of its elements, which `elem` builds.
    pub(super) fn show_list(&mut self, x: &str, elem: FrontendExpr) -> FrontendExpr {
        let name = self.gen_sym("_rt_show_list");
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let shown = concat(vec![var("acc"), call_closure(var("f"), vec![var("h")])]);
            let next = app(
                &name,
                vec![var("f"), var("t"), shown.clone(), str_lit(", ")],
            );
            let next = {
                let first = p2(P::Append, var("acc"), var("sep"));
                let_in("acc", first, next)
            };
            let body = case_expr(
                var("l"),
                vec![
                    alt(TAG_NIL, "Nil", &[], p2(P::Append, var("acc"), str_lit("]"))),
                    alt(TAG_CONS, "Cons", &["h", "t"], next),
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &name,
                false,
                params(&["f", "l", "acc", "sep"]),
                body,
            ));
        }
        app(name, vec![elem, var(x), str_lit("["), str_lit("")])
    }

    /// `show` of the pair `x` with the `show` closures of its parts.
    pub(super) fn show_pair(
        &mut self,
        x: &str,
        first: FrontendExpr,
        second: FrontendExpr,
    ) -> FrontendExpr {
        let show = |b: FrontendExpr| {
            concat(vec![
                str_lit("("),
                call_closure(first.clone(), vec![var("a")]),
                str_lit(", "),
                call_closure(second.clone(), vec![b]),
                str_lit(")"),
            ])
        };
        case_expr(
            var(x),
            vec![alt(TAG_TUPLE2, "_Tuple2", &["a", "b"], show(var("b")))],
            None,
        )
    }
}
