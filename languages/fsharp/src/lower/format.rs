//! `string` and the formats of `printf`, as .NET 8 writes them (ADR 0303).

use super::library::shared;
use super::{LowerCtx, TAG_TUPLE2, TypedExpr};
use crate::typeck::{BOOL, CHAR, FLOAT, FLOAT32, is_integer, tuple};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::float_text::{FloatText, Notation};
use mimoid_lang_common::ir::{
    app, bool_lit, case_expr, float_lit, if_else, int, let_in, p1, p2, prim, simple_fn, str_lit,
    throw_expr, unsupported, var,
};
use mimoid_lang_common::types::Ty;
use std::collections::BTreeSet;

/// The notation of `string` and `%O`.
const STRING: Notation<'_> = Notation {
    fixed: (-3, 17),
    whole: "",
    lone: "",
    exponent: ("E+", "E-"),
    exponent_digits: 2,
    nan: "NaN",
    infinity: "Infinity",
};

/// The notation of `%e` and `%E`, whose exponent has three digits.
fn exponential(upper: bool) -> Notation<'static> {
    Notation {
        exponent: if upper { ("E+", "E-") } else { ("e+", "e-") },
        exponent_digits: 3,
        ..STRING
    }
}

/// The notation of `%g` and `%G`.
fn general(upper: bool) -> Notation<'static> {
    Notation {
        exponent_digits: 2,
        ..exponential(upper)
    }
}

/// The significant digits of `%A`.
const STRUCTURED_DIGITS: i64 = 10;

/// The notation of `%A`.
const STRUCTURED: Notation<'_> = Notation {
    whole: ".0",
    exponent: ("e+", "e-"),
    nan: "nan",
    infinity: "infinity",
    ..STRING
};

/// The characters of a line of `%A`.
const STRUCTURED_WIDTH: i64 = 80;

/// The suffix of an integer in `%A`, or `None` for a type whose values are not all written here.
fn integer_suffix(con: &str) -> Option<&'static str> {
    Some(match con {
        "int" => "",
        "int64" => "L",
        "int16" => "s",
        "sbyte" => "y",
        "byte" => "uy",
        "uint16" => "us",
        "uint32" => "u",
        "nativeint" => "n",
        _ => return None,
    })
}

/// Whether `ty` is a map or a set.
fn is_keyed(ty: &Ty) -> bool {
    matches!(ty.head_con(), Some("Map" | "Set"))
}

fn unsupported_text(is_structured: bool, ty: &Ty) -> String {
    let operation = if is_structured { "%A" } else { "string" };
    format!("unsupported `{operation}` of a map or a set with the type `{ty}` inside")
}

/// The middle of the message of the exception of a negative width.
const NEGATIVE_WIDTH: &str =
    "must be a non-negative value. (Parameter 'totalWidth')\nActual value was ";

/// A width or a precision.
enum Count {
    None,
    Literal(i64),
    /// `*`: the next argument.
    Argument,
}

/// `%[flags][width][.precision]<kind>`.
struct Placeholder {
    left: bool,
    zero: bool,
    /// What precedes a number that is not negative.
    prefix: &'static str,
    width: Count,
    precision: Count,
    kind: char,
}

enum Piece {
    Text(String),
    Placeholder(Placeholder),
}

fn read_count(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Count {
    if chars.next_if_eq(&'*').is_some() {
        return Count::Argument;
    }
    let mut count = None;
    while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)) {
        chars.next();
        count = Some(
            count
                .unwrap_or(0_i64)
                .saturating_mul(10)
                .saturating_add(i64::from(d)),
        );
    }
    count.map_or(Count::None, Count::Literal)
}

fn parse(format: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            text.push(c);
            continue;
        }
        if chars.next_if_eq(&'%').is_some() {
            text.push('%');
            continue;
        }
        let (mut left, mut zero, mut prefix) = (false, false, "");
        while let Some(flag) = chars.next_if(|c| matches!(c, '-' | '0' | '+' | ' ' | '#')) {
            match flag {
                '-' => left = true,
                '0' => zero = true,
                '+' => prefix = "+",
                ' ' => prefix = " ",
                _ => {}
            }
        }
        let width = read_count(&mut chars);
        let precision = if chars.next_if_eq(&'.').is_some() {
            read_count(&mut chars)
        } else {
            Count::None
        };
        if !text.is_empty() {
            pieces.push(Piece::Text(std::mem::take(&mut text)));
        }
        pieces.push(Piece::Placeholder(Placeholder {
            left,
            zero,
            prefix,
            width,
            precision,
            kind: chars.next().unwrap_or('s'),
        }));
    }
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    pieces
}

fn append(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    p2(P::Append, x, y)
}

impl LowerCtx {
    /// The name of the runtime function `part`, which `define` adds to the module once.
    pub(super) fn runtime(&mut self, part: &str, define: impl FnOnce(&mut Self, &str)) -> String {
        let name = self.gen_sym(&format!("_rt_{part}"));
        if self.runtime.borrow_mut().insert(name.clone()) {
            define(self, &name);
        }
        name
    }

    pub(super) fn define(&self, name: &str, params: &[&str], body: FrontendExpr) {
        let params = params.iter().map(|p| (*p).to_owned()).collect();
        let function = simple_fn(name, false, params, body);
        self.funcs.borrow_mut().push(function);
    }

    fn float_text(&mut self) -> FloatText<'static> {
        let text = |name: &str| FloatText {
            name: name.to_owned(),
            pair: (TAG_TUPLE2, "_Tuple2"),
        };
        let name = self.runtime("float", |ctx, name| {
            let functions = text(name).functions(&mut ctx.fresh);
            ctx.funcs.borrow_mut().extend(functions);
        });
        text(&name)
    }

    /// `string` and `%O` of a value.
    pub(super) fn string_of(&mut self, x: TypedExpr) -> Result<FrontendExpr, String> {
        if let Some(ty) = x.ty.as_ref().filter(|ty| is_keyed(ty)) {
            return self.collection_text(false, ty, x.expr.clone());
        }
        Ok(if x.is_string {
            x.expr
        } else if x.is_float {
            self.check_shortest("string", &x)?;
            self.string_of_float(x.expr)
        } else {
            p1(P::IntToStr, x.expr)
        })
    }

    /// The text of a map or a set of the type `ty`: that of `%A` when `is_structured` is set, and
    /// that of `string` and `%O` otherwise.
    fn collection_text(
        &mut self,
        is_structured: bool,
        ty: &Ty,
        value: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        let (first, item) = match ty.spine().1[..] {
            [key, value] => ("map [", tuple(vec![key.clone(), value.clone()])),
            [item] => ("set [", item.clone()),
            _ => return Err(unsupported_text(is_structured, ty)),
        };
        let x = self.fresh.fresh("_item");
        let text = self.item_text(is_structured, &item, var(&x))?;
        let show = self.lift_closure(vec![x], text, &BTreeSet::new());
        let (count, last) = if is_structured {
            (9, "...]")
        } else {
            (3, "... ]")
        };
        let args = vec![show, str_lit(first), str_lit(last), int(count), value];
        let text = app(shared("__show"), args);
        if !is_structured {
            return Ok(text);
        }
        let shown = self.fresh.fresh("_text");
        let fits = p2(P::Le, p1(P::StrLen, var(&shown)), int(STRUCTURED_WIDTH));
        let message = "unsupported `%A` of a map or a set that needs more than one line";
        let stop = unsupported(&mut self.fresh, message);
        Ok(let_in(&shown, text, if_else(fits, var(&shown), stop)))
    }

    /// The text of a key or a value of the type `ty` in a map or a set.
    fn item_text(
        &mut self,
        is_structured: bool,
        ty: &Ty,
        x: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        let append = |x, y| p2(P::Append, x, y);
        let is = |con: &str| *ty == Ty::con(con);
        if is(crate::typeck::STRING) {
            return Ok(if is_structured {
                append(append(str_lit("\""), x), str_lit("\""))
            } else {
                x
            });
        }
        if is(FLOAT) {
            return Ok(if is_structured {
                self.format_float('A', x, int(STRUCTURED_DIGITS))
            } else {
                self.string_of_float(x)
            });
        }
        if is(BOOL) {
            let (yes, no) = if is_structured {
                ("true", "false")
            } else {
                ("True", "False")
            };
            return Ok(if_else(x, str_lit(yes), str_lit(no)));
        }
        if is(CHAR) {
            return Ok(if is_structured {
                self.quoted_char(x)
            } else {
                p1(P::CharToStr, x)
            });
        }
        if let Ty::Con(con) = ty
            && is_integer(ty)
            && let Some(suffix) = integer_suffix(con)
        {
            let text = p1(P::IntToStr, x);
            return Ok(if is_structured && !suffix.is_empty() {
                append(text, str_lit(suffix))
            } else {
                text
            });
        }
        let (tag, symbol, types) = self
            .tuple_case(ty)
            .ok_or_else(|| unsupported_text(is_structured, ty))?;
        self.ctors
            .borrow_mut()
            .register_fixed(symbol.clone(), tag, types.len());
        let bindings: Vec<String> = types.iter().map(|_| self.fresh.fresh("_f")).collect();
        let mut text = str_lit("(");
        for (i, (item, name)) in types.iter().zip(&bindings).enumerate() {
            let shown = self.item_text(is_structured, item, var(name))?;
            let separator = if i == 0 { "" } else { ", " };
            text = append(append(text, str_lit(separator)), shown);
        }
        let alt = FrontendAlt {
            tag,
            ctor_name: symbol,
            bindings,
            body: append(text, str_lit(")")),
        };
        Ok(case_expr(x, vec![alt], None))
    }

    /// `%A` of a character.
    fn quoted_char(&mut self, c: FrontendExpr) -> FrontendExpr {
        let name = self.runtime("quoted_char", |ctx, name| {
            let append = |x, y| p2(P::Append, x, y);
            let c = || var("c");
            let is = |code| p2(P::Eq, c(), int(code));
            let digit = |unit| p1(P::IntToStr, p2(P::Mod, p2(P::Div, c(), int(unit)), int(10)));
            let code = append(
                append(str_lit("\\"), digit(100)),
                append(digit(10), digit(1)),
            );
            let is_control = if_else(
                p2(P::Lt, c(), int(32)),
                bool_lit(true),
                if_else(
                    p2(P::Lt, c(), int(127)),
                    bool_lit(false),
                    p2(P::Lt, c(), int(160)),
                ),
            );
            let plain = if_else(is_control, code, p1(P::CharToStr, c()));
            let escapes = [('\'', "\\'"), ('\\', "\\\\"), ('\u{8}', "\\b")];
            let text = escapes.into_iter().fold(plain, |rest, (escaped, text)| {
                if_else(is(i64::from(u32::from(escaped))), str_lit(text), rest)
            });
            let quoted = append(append(str_lit("'"), text), str_lit("'"));
            ctx.define(name, &["c"], quoted);
        });
        app(name, vec![c])
    }

    /// An error when `x` is a `float32`: the shortest text that gives the number back is not that
    /// of the `float` that holds it.
    fn check_shortest(&self, operation: &str, x: &TypedExpr) -> Result<(), String> {
        if self.is_single(operation, x)? {
            Err(format!("unsupported `{operation}` of a `{FLOAT32}`"))
        } else {
            Ok(())
        }
    }

    fn string_of_float(&mut self, d: FrontendExpr) -> FrontendExpr {
        let texts = self.float_text();
        let name = self.runtime("float_string", |ctx, name| {
            ctx.define(name, &["d"], texts.shortest("d", 0, &STRING));
        });
        app(name, vec![d])
    }

    /// `%f`, `%e` and `%g`, or `%A`, of a floating point number with the precision `p`.
    fn format_float(&mut self, kind: char, d: FrontendExpr, p: FrontendExpr) -> FrontendExpr {
        let texts = self.float_text();
        let kind = if kind == 'F' { 'f' } else { kind };
        let name = self.runtime(&format!("float_{kind}"), |ctx, name| {
            let upper = kind.is_ascii_uppercase();
            let body = match kind {
                'f' => texts.decimals("d", "p", STRING.nan, STRING.infinity),
                'e' | 'E' => texts.exponential("d", "p", &exponential(upper)),
                'A' => texts.general("d", "p", &STRUCTURED),
                _ => if_else(
                    p2(P::Eq, var("p"), int(0)),
                    texts.shortest("d", 0, &general(upper)),
                    texts.general("d", "p", &general(upper)),
                ),
            };
            // .NET reads the format of a negative precision, such as `f-2`, as a literal text.
            let minus = if_else(
                p2(P::FLt, var("d"), float_lit(0.0)),
                str_lit("-"),
                str_lit(""),
            );
            let format = append(str_lit(kind.to_string()), p1(P::IntToStr, var("p")));
            let literal = append(minus, format);
            let negative = p2(P::Lt, var("p"), int(0));
            ctx.define(name, &["d", "p"], if_else(negative, literal, body));
        });
        app(name, vec![d, p])
    }

    /// `s` with the text `c` repeated `n` times after it.
    fn repeated(&mut self, s: FrontendExpr, n: FrontendExpr, c: FrontendExpr) -> FrontendExpr {
        let name = self.runtime("repeated", |ctx, name| {
            let longer = append(var("s"), var("c"));
            let again = app(name, vec![longer, p2(P::Sub, var("n"), int(1)), var("c")]);
            let body = if_else(p2(P::Le, var("n"), int(0)), var("s"), again);
            ctx.define(name, &["s", "n", "c"], body);
        });
        app(name, vec![s, n, c])
    }

    /// The length of `s` in UTF-16 code units, which .NET counts a width in.
    fn text_length(&mut self, s: FrontendExpr) -> FrontendExpr {
        let name = self.runtime("text_length", |ctx, name| {
            // A character has a unit for its first byte, and another when it has four bytes.
            let units = if_else(
                p2(P::Eq, p2(P::BitAnd, var("b"), int(0xc0)), int(0x80)),
                int(0),
                if_else(p2(P::Ge, var("b"), int(0xf0)), int(2), int(1)),
            );
            let next = p2(P::Add, var("i"), int(1));
            let again = app(name, vec![var("s"), next, p2(P::Add, var("n"), units)]);
            let byte = p2(P::StrByteAt, var("s"), var("i"));
            let done = p2(P::Ge, var("i"), p1(P::StrLen, var("s")));
            let body = if_else(done, var("n"), let_in("b", byte, again));
            ctx.define(name, &["s", "i", "n"], body);
        });
        app(name, vec![s, int(0), int(0)])
    }

    /// The text `s` in the width `w`.
    fn text_field(&mut self, w: FrontendExpr, s: FrontendExpr, left: bool) -> FrontendExpr {
        let part = if left { "text_left" } else { "text_right" };
        let name = self.runtime(part, |ctx, name| {
            let missing = p2(P::Sub, var("w"), ctx.text_length(var("s")));
            let body = if left {
                ctx.repeated(var("s"), missing, str_lit(" "))
            } else {
                append(ctx.repeated(str_lit(""), missing, str_lit(" ")), var("s"))
            };
            ctx.define(name, &["w", "s"], body);
        });
        app(name, vec![w, s])
    }

    /// The number `sign` and `digits` in the width `w`. The zeros of `zero` stand between them.
    fn number_field(
        &mut self,
        w: FrontendExpr,
        (sign, digits): (FrontendExpr, FrontendExpr),
        left: bool,
        zero: bool,
    ) -> FrontendExpr {
        let part = if left { "number_left" } else { "number_right" };
        let name = self.runtime(part, |ctx, name| {
            let length = p2(
                P::Add,
                p1(P::StrLen, var("sign")),
                p1(P::StrLen, var("digits")),
            );
            let missing = p2(P::Sub, var("w"), length);
            let body = if left {
                let number = append(var("sign"), var("digits"));
                ctx.repeated(number, missing, var("c"))
            } else {
                let filled = if_else(
                    var("zero"),
                    append(var("sign"), var("fill")),
                    append(var("fill"), var("sign")),
                );
                let fill = ctx.repeated(str_lit(""), missing, var("c"));
                let_in("fill", fill, append(filled, var("digits")))
            };
            let c = if_else(var("zero"), str_lit("0"), str_lit(" "));
            let params = ["w", "sign", "digits", "zero"];
            ctx.define(name, &params, let_in("c", c, body));
        });
        app(name, vec![w, sign, digits, bool_lit(zero)])
    }

    /// The value of a width of the arguments, which .NET rejects when it is negative.
    fn width_argument(&mut self, w: FrontendExpr) -> FrontendExpr {
        let name = self.runtime("width", |ctx, name| {
            let w = || p1(P::IntToStr, var("w"));
            let head = append(append(str_lit("totalWidth ('"), w()), str_lit("') "));
            let message = append(
                append(head, str_lit(NEGATIVE_WIDTH)),
                append(w(), str_lit(".")),
            );
            let error = throw_expr(message);
            let negative = p2(P::Lt, var("w"), int(0));
            ctx.define(name, &["w"], if_else(negative, error, var("w")));
        });
        app(name, vec![w])
    }

    /// The value `x` as `to` writes it, with the width `w` and the precision `p`.
    fn placeholder(
        &mut self,
        to: &Placeholder,
        x: TypedExpr,
        w: Option<FrontendExpr>,
        p: Option<FrontendExpr>,
    ) -> Result<FrontendExpr, String> {
        let is_float = matches!(to.kind, 'e' | 'E' | 'f' | 'F' | 'g' | 'G');
        let is_shortest = match to.kind {
            'g' | 'G' => matches!(to.precision, Count::Argument | Count::Literal(0)),
            kind => !is_float && x.is_float && !matches!(kind, 's' | 'b' | 'c'),
        };
        if is_shortest {
            self.check_shortest(&format!("%{}", to.kind), &x)?;
        }
        let text = match to.kind {
            's' => x.expr,
            'c' => p1(P::CharToStr, x.expr),
            'b' => if_else(x.expr, str_lit("true"), str_lit("false")),
            'O' | 'M' => self.string_of(x)?,
            // .NET ignores the width and the precision of a number in `%A`.
            'A' if x.is_float => {
                return Ok(self.format_float('A', x.expr, int(STRUCTURED_DIGITS)));
            }
            'A' => {
                return match x.ty.as_ref().filter(|ty| is_keyed(ty)) {
                    Some(ty) => self.collection_text(true, ty, x.expr.clone()),
                    None => self.string_of(x),
                };
            }
            _ => {
                let value = self.fresh.fresh("_value");
                let v = || var(&value);
                // Only a floating point number has the type of `%f`.
                let (d, finite, positive) = if is_float || x.is_float {
                    let d = match x.expr {
                        FrontendExpr::IntLit(_) => p1(P::IntToFloat, x.expr),
                        d => d,
                    };
                    let finite = p2(P::FEq, p2(P::FSub, v(), v()), float_lit(0.0));
                    (d, finite, p2(P::FLe, float_lit(0.0), v()))
                } else {
                    (x.expr, bool_lit(true), p2(P::Le, int(0), v()))
                };
                let text = if is_float {
                    self.format_float(to.kind, v(), p.unwrap_or_else(|| int(6)))
                } else if x.is_float {
                    self.string_of_float(v())
                } else {
                    p1(P::IntToStr, v())
                };
                if w.is_none() && to.prefix.is_empty() {
                    return Ok(let_in(value, d, text));
                }
                let (width, shown) = (self.fresh.fresh("_width"), self.fresh.fresh("_text"));
                let s = || var(&shown);
                // .NET fills the right of an integer with spaces even for `0`.
                let zero = to.zero && (is_float || !to.left);
                let unsigned = (str_lit(to.prefix), s());
                let rest = p2(P::Sub, p1(P::StrLen, s()), int(1));
                let digits = prim(P::StrSlice, vec![s(), int(1), rest]);
                let positive = if_else(
                    positive,
                    self.number_field(var(&width), unsigned, to.left, zero),
                    self.number_field(var(&width), (str_lit("-"), digits), to.left, zero),
                );
                let field = if_else(finite, positive, self.text_field(var(&width), s(), to.left));
                let field = let_in(value, d, let_in(shown, text, field));
                return Ok(let_in(width, w.unwrap_or_else(|| int(0)), field));
            }
        };
        Ok(match w {
            Some(w) => self.text_field(w, text, to.left),
            None => text,
        })
    }

    /// The text of the call `sprintf args`, whose first argument is the format.
    pub(super) fn format_args(&mut self, args: &[TypedExpr]) -> Result<FrontendExpr, String> {
        let Some((first, rest)) = args.split_first() else {
            return Ok(str_lit(""));
        };
        let FrontendExpr::StrLit(ref format) = first.expr else {
            return Ok(first.expr.clone());
        };
        if rest.is_empty() && !format.contains("%%") {
            return Ok(first.expr.clone());
        }
        let mut values = rest.iter().cloned();
        let mut parts = Vec::new();
        for piece in parse(format) {
            let to = match piece {
                Piece::Text(text) => {
                    parts.push(str_lit(text));
                    continue;
                }
                Piece::Placeholder(to) => to,
            };
            let w = match to.width {
                Count::None => None,
                Count::Literal(w) => Some(int(w)),
                Count::Argument => values.next().map(|w| self.width_argument(w.expr)),
            };
            let p = match to.precision {
                Count::None => None,
                Count::Literal(p) => Some(int(p)),
                Count::Argument => values.next().map(|p| p.expr),
            };
            if let Some(x) = values.next() {
                parts.push(self.placeholder(&to, x, w, p)?);
            }
        }
        Ok(parts
            .into_iter()
            .reduce(append)
            .unwrap_or_else(|| str_lit("")))
    }
}
