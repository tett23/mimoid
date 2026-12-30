//! The functions on strings (ADR 0321). A string is UTF-8 bytes, and Idris 2 counts code points.

use super::check::Prim;
use super::{LowerCtx, TAG_CONS, TAG_NIL, TypedExpr};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::exact;
use mimoid_lang_common::ir::{
    Fresh, and, app, bind, case_expr, cell, get, if_else, int, let_in, make_con, p1, p2, prim, seq,
    set, simple_fn, str_lit, throw_expr, var, while_loop,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::utf8::{byte_at, count_chars, encode, encoded_len, utf8_decode, utf8_len};

/// The number of arguments of the function `raw` of this module.
pub(super) fn arity(raw: &str) -> Option<usize> {
    Some(match raw {
        "prim__strLength" | "prim__strHead" | "strHead" | "strTail" | "strUncons" | "unpack"
        | "fastUnpack" | "pack" | "fastPack" | "singleton" | "reverse" | "toUpper" | "toLower"
        | "ord" | "chr" => 1,
        "strIndex" | "strCons" => 2,
        "strSubstr" | "substr" | "padLeft" => 3,
        _ => return None,
    })
}

/// The part of `s` from byte `from` to byte `to`.
fn slice(s: &str, from: &str, to: FrontendExpr) -> FrontendExpr {
    prim(
        P::StrSlice,
        vec![var(s), var(from), p2(P::Sub, to, var(from))],
    )
}

fn len(s: &str) -> FrontendExpr {
    p1(P::StrLen, var(s))
}

/// The code point at byte `at` of `s`.
fn decode(f: &mut Fresh, s: &str, at: &str) -> FrontendExpr {
    bind(f, utf8_len(byte_at(s, var(at))), |f, n| {
        utf8_decode(f, s, at, n)
    })
}

/// The letters from `lo` to `hi` in `c` are `delta` further.
fn shift_letters(c: &str, lo: char, hi: char, delta: i64) -> FrontendExpr {
    let within = and(
        p2(P::Ge, var(c), int(i64::from(u32::from(lo)))),
        p2(P::Le, var(c), int(i64::from(u32::from(hi)))),
    );
    if_else(within, p2(P::Add, var(c), int(delta)), var(c))
}

impl LowerCtx {
    /// A call of the function `raw` of this module at `nm`, with all its arguments.
    pub(super) fn text_call(
        &mut self,
        nm: &CstNode,
        raw: &str,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let of = self.decisions.operands(nm).0;
        let is_text = args[0].is_str || of == Some(Prim::String);
        let mut args = args.into_iter().map(|a| a.expr);
        let mut arg = || args.next().expect("the call has all arguments");
        Ok(match raw {
            "prim__strLength" => TypedExpr::scalar(self.count(arg())),
            "prim__strHead" | "strHead" => TypedExpr::scalar(self.char_at(arg(), int(0))),
            "strIndex" => TypedExpr::scalar(self.char_at(arg(), arg())),
            "strTail" => TypedExpr::text(self.tail(arg())),
            "strUncons" => {
                let s = self.fresh.fresh("_s");
                let e = arg();
                let is_empty = p2(P::Eq, len(&s), int(0));
                let pair = make_con(
                    super::TAG_TUPLE2,
                    "_Tuple2",
                    vec![self.char_at(var(&s), int(0)), self.tail(var(&s))],
                );
                let body = if_else(
                    is_empty,
                    make_con(super::TAG_NOTHING, "Nothing", Vec::new()),
                    make_con(super::TAG_JUST, "Just", vec![pair]),
                );
                TypedExpr::scalar(let_in(&s, e, body))
            }
            "strCons" => {
                let first = p1(P::CharToStr, arg());
                TypedExpr::text(p2(P::Append, first, arg()))
            }
            "strSubstr" => TypedExpr::text(self.substring(arg(), arg(), arg())),
            "padLeft" => TypedExpr::text(self.pad_left(arg(), arg(), arg())),
            "substr" => {
                let (from, size, s) = (arg(), arg(), arg());
                // An index above 62 bits is after the end of every string.
                let from = bind(&mut self.fresh, from, |_, n| {
                    if_else(exact::is_small(n), exact::raw(var(n)), int(i64::MAX))
                });
                let size = TypedExpr::scalar(size);
                let size = self.lower_cast(size, Some(Prim::Nat), Prim::named("Int"));
                TypedExpr::text(self.substring(from, size.expr, s))
            }
            "unpack" | "fastUnpack" => {
                let f = self.unpack_fn();
                TypedExpr::scalar(app(f, vec![arg(), int(0)]))
            }
            "pack" | "fastPack" => TypedExpr::text(self.pack(arg())),
            "singleton" => TypedExpr::text(p1(P::CharToStr, arg())),
            "ord" => TypedExpr::scalar(arg()),
            "chr" => {
                let n = TypedExpr::scalar(arg());
                self.lower_cast(n, Prim::named("Int"), Some(Prim::Char))
            }
            "reverse" if is_text => TypedExpr::text(self.reverse_text(arg())),
            "reverse" if self.decisions.is_list(nm) => TypedExpr::scalar(self.reverse_list(arg())),
            "toUpper" | "toLower" if is_text => TypedExpr::text(self.map_ascii(raw, arg())),
            "toUpper" | "toLower" if of == Some(Prim::Char) => {
                TypedExpr::scalar(bind(&mut self.fresh, arg(), |_, c| shifted(raw, c)))
            }
            _ => {
                let message = self
                    .decisions
                    .unsupported(nm, raw)
                    .unwrap_or_else(|| format!("`{raw}` is not supported for this type"));
                return self.refuse(nm, &message);
            }
        })
    }

    /// Calls the function `name` of the run time, which has the parameters `params` and is
    /// emitted once with the body that `body` gives.
    fn rt(
        &mut self,
        name: &str,
        params: &[&str],
        args: Vec<FrontendExpr>,
        body: impl FnOnce(&mut Fresh) -> FrontendExpr,
    ) -> FrontendExpr {
        let name = self.gen_sym(name);
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let body = body(&mut self.fresh);
            let params = params.iter().map(|p| (*p).to_owned()).collect();
            self.funcs.push(simple_fn(&name, false, params, body));
        }
        app(name, args)
    }

    /// The number of characters of `s`.
    pub(super) fn count(&mut self, s: FrontendExpr) -> FrontendExpr {
        self.rt("_rt_str_count", &["s"], vec![s], |f| {
            count_chars(f, "s", int(0), len("s"))
        })
    }

    /// The byte after `n` characters of the string `s` from byte `from`, or the end of `s`.
    fn skip(&mut self, s: &str, from: FrontendExpr, n: FrontendExpr) -> FrontendExpr {
        let args = vec![var(s), from, n];
        self.rt("_rt_str_skip", &["s", "from", "n"], args, |f| {
            cell(f, var("from"), |f, at| {
                cell(f, var("n"), |f, left| {
                    let more = and(p2(P::Gt, get(left), int(0)), p2(P::Lt, get(at), len("s")));
                    let next = p2(P::Add, get(at), utf8_len(byte_at("s", get(at))));
                    let step = seq(
                        f,
                        vec![set(at, next)],
                        set(left, p2(P::Sub, get(left), int(1))),
                    );
                    seq(f, vec![while_loop(more, step)], get(at))
                })
            })
        })
    }

    /// The character of the string `s` at the position `i`. A position outside the string stops
    /// the program, as in Idris 2.
    pub(super) fn char_at(&mut self, s: FrontendExpr, i: FrontendExpr) -> FrontendExpr {
        let [s_var, i_var, at] = ["_s", "_i", "_at"].map(|n| self.fresh.fresh(n));
        let shown = self.show_string(var(&s_var));
        let message = [
            str_lit("Exception in string-ref: "),
            p1(P::IntToStr, var(&i_var)),
            str_lit(" is not a valid index for "),
            shown,
            str_lit("\n"),
        ]
        .into_iter()
        .reduce(|x, y| p2(P::Append, x, y))
        .expect("the message has parts");
        let place = self.skip(&s_var, int(0), var(&i_var));
        let inside = and(
            p2(P::Ge, var(&i_var), int(0)),
            p2(P::Lt, var(&at), len(&s_var)),
        );
        let read = self.rt(
            "_rt_str_decode",
            &["s", "at"],
            vec![var(&s_var), var(&at)],
            |f| decode(f, "s", "at"),
        );
        let body = let_in(&at, place, if_else(inside, read, throw_expr(message)));
        let_in(&s_var, s, let_in(&i_var, i, body))
    }

    /// `s` without its first character, which must exist.
    fn tail(&mut self, s: FrontendExpr) -> FrontendExpr {
        self.rt("_rt_str_tail", &["s"], vec![s], |f| {
            let message =
                "Exception in substring: 1 and 0 are not valid start/end indices for \"\"\n";
            let rest = bind(f, utf8_len(byte_at("s", int(0))), |_, n| {
                slice("s", n, len("s"))
            });
            let empty = p2(P::Eq, len("s"), int(0));
            if_else(empty, throw_expr(str_lit(message)), rest)
        })
    }

    /// `s` padded on the left with `c` until it has at least `n` characters.
    fn pad_left(&mut self, n: FrontendExpr, c: FrontendExpr, s: FrontendExpr) -> FrontendExpr {
        let n = bind(&mut self.fresh, n, |_, n| {
            if_else(exact::is_small(n), exact::raw(var(n)), int(i64::MAX))
        });
        self.rt("_rt_pad_left", &["n", "c", "s"], vec![n, c, s], |f| {
            let len_c = count_chars(f, "s", int(0), len("s"));
            bind(f, p2(P::Sub, var("n"), len_c), |f, pad| {
                let build = bind(f, p2(P::Mul, var(pad), encoded_len("c")), |f, bytes| {
                    bind(f, p1(P::BytesNew, var(bytes)), |f, buf| {
                        cell(f, int(0), |f, at| {
                            let more = p2(P::Lt, get(at), var(bytes));
                            let step = bind(f, get(at), |f, cur| set(at, encode(f, buf, cur, "c")));
                            seq(
                                f,
                                vec![while_loop(more, step)],
                                p2(P::Append, var(buf), var("s")),
                            )
                        })
                    })
                });
                if_else(p2(P::Le, var(pad), int(0)), var("s"), build)
            })
        })
    }

    /// The part of `s` of at most `size` characters that starts at the character `from`. A
    /// negative number is `0`.
    fn substring(
        &mut self,
        from: FrontendExpr,
        size: FrontendExpr,
        s: FrontendExpr,
    ) -> FrontendExpr {
        let [from_var, size_var, s_var, start] =
            ["_from", "_size", "_s", "_start"].map(|n| self.fresh.fresh(n));
        let place = self.skip(&s_var, int(0), var(&from_var));
        let end = self.skip(&s_var, var(&start), var(&size_var));
        let part = let_in(&start, place, slice(&s_var, &start, end));
        let part = let_in(&s_var, s, part);
        let_in(&from_var, from, let_in(&size_var, size, part))
    }

    /// The symbol of the function that gives the characters of a string from a byte on.
    pub(super) fn unpack_fn(&mut self) -> String {
        let name = self.gen_sym("_rt_unpack");
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let f = &mut self.fresh;
            let rest = bind(f, utf8_len(byte_at("_s", var("_i"))), |f, n| {
                let next = app(&name, vec![var("_s"), p2(P::Add, var("_i"), var(n))]);
                let first = utf8_decode(f, "_s", "_i", n);
                make_con(TAG_CONS, "Cons", vec![first, next])
            });
            let body = if_else(
                p2(P::Ge, var("_i"), len("_s")),
                make_con(TAG_NIL, "Nil", Vec::new()),
                rest,
            );
            let params = vec!["_s".to_owned(), "_i".to_owned()];
            self.funcs.push(simple_fn(&name, false, params, body));
        }
        name
    }

    /// The string of the characters `chars`.
    fn pack(&mut self, chars: FrontendExpr) -> FrontendExpr {
        let [cs, size, buf] = ["_cs", "_size", "_buf"].map(|n| self.fresh.fresh(n));
        let size_fn = self.gen_sym("_rt_pack_size");
        let args = vec![var(&cs), int(0)];
        let total = self.rt("_rt_pack_size", &["cs", "n"], args, |_| {
            let n = p2(P::Add, var("n"), encoded_len("c"));
            let rest = app(size_fn, vec![var("rest"), n]);
            over_list("cs", var("n"), "c", rest)
        });
        let fill_fn = self.gen_sym("_rt_pack_fill");
        let args = vec![var(&cs), var(&buf), int(0)];
        let filled = self.rt("_rt_pack_fill", &["cs", "buf", "at"], args, |f| {
            let at = encode(f, "buf", "at", "c");
            let rest = app(fill_fn, vec![var("rest"), var("buf"), at]);
            over_list("cs", var("buf"), "c", rest)
        });
        let new = p1(P::BytesNew, var(&size));
        let_in(&cs, chars, let_in(&size, total, let_in(&buf, new, filled)))
    }

    fn reverse_list(&mut self, xs: FrontendExpr) -> FrontendExpr {
        let name = self.gen_sym("_rt_reverse");
        let nil = make_con(TAG_NIL, "Nil", Vec::new());
        self.rt("_rt_reverse", &["xs", "acc"], vec![xs, nil], |_| {
            let acc = make_con(TAG_CONS, "Cons", vec![var("x"), var("acc")]);
            let rest = app(name, vec![var("rest"), acc]);
            over_list("xs", var("acc"), "x", rest)
        })
    }

    /// The characters of `s` from the last to the first.
    fn reverse_text(&mut self, s: FrontendExpr) -> FrontendExpr {
        self.rt("_rt_str_reverse", &["s"], vec![s], |f| {
            fill(f, |f, buf, at| {
                let n = utf8_len(byte_at("s", var(at)));
                let copy = bind(f, n.clone(), |f, n| {
                    let from = p2(P::Sub, len("s"), p2(P::Add, var(at), var(n)));
                    cell(f, int(0), |f, k| {
                        let to = p2(P::Add, from, get(k));
                        let byte = byte_at("s", p2(P::Add, var(at), get(k)));
                        let copy = prim(P::BytesSet, vec![var(buf), to, byte]);
                        let step = seq(f, vec![copy], set(k, p2(P::Add, get(k), int(1))));
                        while_loop(p2(P::Lt, get(k), var(n)), step)
                    })
                });
                (copy, n)
            })
        })
    }

    /// `toUpper` or `toLower`, which change only the ASCII letters. The bytes of the other
    /// characters are not letters.
    fn map_ascii(&mut self, raw: &str, s: FrontendExpr) -> FrontendExpr {
        self.rt(&format!("_rt_str_{raw}"), &["s"], vec![s], |f| {
            fill(f, |f, buf, at| {
                let write = bind(f, byte_at("s", var(at)), |_, b| {
                    prim(P::BytesSet, vec![var(buf), var(at), shifted(raw, b)])
                });
                (write, int(1))
            })
        })
    }
}

/// New bytes as many as those of `s`. `step` writes for the byte `at` of `s`, and says how many
/// bytes further the next one is.
fn fill(
    f: &mut Fresh,
    step: impl FnOnce(&mut Fresh, &str, &str) -> (FrontendExpr, FrontendExpr),
) -> FrontendExpr {
    bind(f, p1(P::BytesNew, len("s")), |f, buf| {
        cell(f, int(0), |f, next| {
            let body = bind(f, get(next), |f, at| {
                let (write, size) = step(f, buf, at);
                seq(f, vec![write], set(next, p2(P::Add, var(at), size)))
            });
            let more = p2(P::Lt, get(next), len("s"));
            seq(f, vec![while_loop(more, body)], var(buf))
        })
    })
}

/// The character `c` after `toUpper` or `toLower`.
fn shifted(raw: &str, c: &str) -> FrontendExpr {
    if raw == "toUpper" {
        shift_letters(c, 'a', 'z', -32)
    } else {
        shift_letters(c, 'A', 'Z', 32)
    }
}

/// `nil` when the list `xs` is empty, or `cons` with its parts in `x` and `rest`.
fn over_list(xs: &str, nil: FrontendExpr, x: &str, cons: FrontendExpr) -> FrontendExpr {
    let alt = |tag, ctor_name: &str, bindings: &[&str], body| FrontendAlt {
        tag,
        ctor_name: ctor_name.to_owned(),
        bindings: bindings.iter().map(|b| (*b).to_owned()).collect(),
        body,
    };
    let alts = vec![
        alt(TAG_NIL, "Nil", &[], nil),
        alt(TAG_CONS, "Cons", &[x, "rest"], cons),
    ];
    case_expr(var(xs), alts, None)
}
