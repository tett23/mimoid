//! `string` and the formats of `printf`, as .NET 8 writes them (ADR 0303).

use super::exceptions::{OUT_OF_RANGE, raise};
use super::integer::is_unsigned_64;
use super::operators::undetermined;
use super::{Binding, LowerCtx, TAG_TUPLE2, TypedExpr, error_at};
use crate::typeck::{BOOL, CHAR, FLOAT, FLOAT32, INT, is_integer};
use mimoid::frontend_ir::{FrontendExpr, PrimOp as P};
use mimoid_lang_common::float_text::{FloatText, Notation};
use mimoid_lang_common::ir::{
    app, bind, bool_lit, float_lit, if_else, int, let_in, p1, p2, prim, rt_println, rt_putstr,
    simple_fn, str_lit, unsupported as stop, var,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use mimoid_lang_common::width::wrap;
use std::collections::{BTreeMap, BTreeSet};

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

/// The middle of the message of the exception of a negative width.
const NEGATIVE_WIDTH: &str =
    "must be a non-negative value. (Parameter 'totalWidth')\nActual value was ";

/// The functions that take a format.
pub(super) const PRINTERS: [&str; 3] = ["printf", "printfn", "sprintf"];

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

/// The placeholder after a `%`, or `None` when F# refuses it (`CheckFormatStrings.fs` of the F#
/// compiler).
fn read_placeholder(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<Placeholder> {
    let (mut left, mut zero, mut prefix) = (false, false, "");
    while let Some(flag) = chars.next_if(|c| matches!(c, '-' | '0' | '+' | ' ')) {
        let is_repeated = match flag {
            '-' => std::mem::replace(&mut left, true),
            '0' => std::mem::replace(&mut zero, true),
            _ => !std::mem::replace(&mut prefix, if flag == '+' { "+" } else { " " }).is_empty(),
        };
        if is_repeated {
            return None;
        }
    }
    let width = read_count(chars);
    let precision = if chars.next_if_eq(&'.').is_some() {
        Some(read_count(chars)).filter(|count| !matches!(count, Count::None))?
    } else {
        Count::None
    };
    let has_precision = !matches!(precision, Count::None);
    let kind = chars.next()?;
    let is_valid = match kind {
        'd' | 'i' | 'u' | 'x' | 'X' | 'o' | 'B' => !has_precision,
        's' | 'b' | 'c' | 'O' | 'a' | 't' => !has_precision && !zero && prefix.is_empty(),
        'A' => prefix != " ",
        'e' | 'E' | 'f' | 'F' | 'g' | 'G' | 'M' | '%' => true,
        _ => false,
    };
    is_valid.then_some(Placeholder {
        left,
        zero,
        prefix,
        width,
        precision,
        kind,
    })
}

fn parse(format: &str) -> Result<Vec<Piece>, String> {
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
        let rest: String = chars.clone().collect();
        let placeholder = read_placeholder(&mut chars);
        let shown = &rest[..rest.len() - chars.clone().map(char::len_utf8).sum::<usize>()];
        let Some(placeholder) = placeholder else {
            return Err(format!("invalid format `%{shown}`"));
        };
        // `%M` writes a `decimal`, and `%-5%` is a `%` with a warning.
        if matches!(placeholder.kind, 'a' | 't' | 'M' | '%') {
            return Err(format!("unsupported format `%{shown}`"));
        }
        if !text.is_empty() {
            pieces.push(Piece::Text(std::mem::take(&mut text)));
        }
        pieces.push(Piece::Placeholder(placeholder));
    }
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    Ok(pieces)
}

/// The conversions of the arguments of `format`, where `*` is a width or a precision.
fn arguments(format: &str) -> Result<Vec<char>, String> {
    let is_argument = |count: &Count| matches!(count, Count::Argument);
    Ok(parse(format)?
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Placeholder(to) => Some(to),
            Piece::Text(_) => None,
        })
        .flat_map(|to| {
            let stars = [&to.width, &to.precision].map(|c| is_argument(c).then_some('*'));
            stars
                .into_iter()
                .flatten()
                .chain([to.kind])
                .collect::<Vec<_>>()
        })
        .collect())
}

/// The type of an argument of the conversion `kind`, or `None` when it takes values of every type.
fn argument_type(kind: char) -> Option<Ty> {
    Some(Ty::con(match kind {
        'e' | 'E' | 'f' | 'F' | 'g' | 'G' => FLOAT,
        's' => crate::typeck::STRING,
        'b' => BOOL,
        'c' => CHAR,
        'A' | 'O' => return None,
        _ => INT,
    }))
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

    /// An error when `x` is a `float32`: the shortest text that gives the number back is not that
    /// of the `float` that holds it.
    pub(super) fn check_shortest(&self, operation: &str, x: &TypedExpr) -> Result<(), String> {
        if self.is_single(operation, x)? {
            Err(format!("unsupported `{operation}` of a `{FLOAT32}`"))
        } else {
            Ok(())
        }
    }

    /// `%A` of a floating point number.
    pub(super) fn structured_float(&mut self, x: FrontendExpr) -> FrontendExpr {
        self.format_float('A', x, int(STRUCTURED_DIGITS))
    }

    pub(super) fn string_of_float(&mut self, d: FrontendExpr) -> FrontendExpr {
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
    pub(super) fn repeated(
        &mut self,
        s: FrontendExpr,
        n: FrontendExpr,
        c: FrontendExpr,
    ) -> FrontendExpr {
        let name = self.runtime("repeated", |ctx, name| {
            let longer = append(var("s"), var("c"));
            let again = app(name, vec![longer, p2(P::Sub, var("n"), int(1)), var("c")]);
            let body = if_else(p2(P::Le, var("n"), int(0)), var("s"), again);
            ctx.define(name, &["s", "n", "c"], body);
        });
        app(name, vec![s, n, c])
    }

    /// The length of `s` in UTF-16 code units, which .NET counts a width in.
    pub(super) fn text_length(&mut self, s: FrontendExpr) -> FrontendExpr {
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
            let error = raise(OUT_OF_RANGE, message);
            let negative = p2(P::Lt, var("w"), int(0));
            ctx.define(name, &["w"], if_else(negative, error, var("w")));
        });
        app(name, vec![w])
    }

    /// The digits of the integer `n` without a sign in the radix `2^shift`.
    fn radix_text(&mut self, n: FrontendExpr, shift: i64, upper: bool) -> FrontendExpr {
        let name = self.runtime("radix", |ctx, name| {
            let digit = p2(P::Sub, p2(P::Shl, int(1), var("shift")), int(1));
            let digit = p2(P::BitAnd, var("n"), digit);
            let letter = p2(P::Add, var("letters"), var("digit"));
            let code = if_else(
                p2(P::Lt, var("digit"), int(10)),
                p2(P::Add, int(i64::from(b'0')), var("digit")),
                letter,
            );
            let last = p1(P::CharToStr, code);
            let args = vec![var("rest"), var("shift"), var("letters")];
            let more = append(app(name, args), last.clone());
            let body = if_else(p2(P::Eq, var("rest"), int(0)), last, more);
            let rest = p2(P::LShr, var("n"), var("shift"));
            let body = let_in("digit", digit, let_in("rest", rest, body));
            ctx.define(name, &["n", "shift", "letters"], body);
        });
        let ten = i64::from(if upper { b'A' } else { b'a' }) - 10;
        app(name, vec![n, int(shift), int(ten)])
    }

    /// The value of the integer `x` that `%kind` writes, and whether it has no sign. The formats
    /// of the bits of a negative number need the width of its type.
    fn integer_value(
        &mut self,
        place: &str,
        kind: char,
        x: TypedExpr,
    ) -> Result<(FrontendExpr, bool), String> {
        let is_decimal = matches!(kind, 'd' | 'i');
        let Some(ty) = &x.ty else {
            if x.is_float || x.is_string || x.is_array {
                return Err(format!(
                    "unsupported `%{kind}` of a value that is no integer"
                ));
            }
            if is_decimal || self.is_untyped() {
                return Ok((x.expr, false));
            }
            let message = format!("{place}: {}", undetermined(&format!("%{kind}")));
            let unknown = stop(&mut self.fresh, &message);
            let value = bind(&mut self.fresh, x.expr, |_, n| {
                if_else(p2(P::Lt, var(n), int(0)), unknown, var(n))
            });
            return Ok((value, true));
        };
        let Some((bits, _)) = self.integer_size(ty).filter(|_| is_integer(ty)) else {
            return Err(format!("unsupported `%{kind}` of the type `{ty}`"));
        };
        Ok(if is_decimal {
            let is_unsigned = is_unsigned_64(ty);
            (x.expr, is_unsigned)
        } else {
            (wrap(bits, false, x.expr), true)
        })
    }

    /// The text of the integer `n` that `%kind` writes, without a width.
    fn integer_text(&mut self, kind: char, is_unsigned: bool, n: FrontendExpr) -> FrontendExpr {
        match kind {
            'x' | 'X' => self.radix_text(n, 4, kind == 'X'),
            'o' => self.radix_text(n, 3, false),
            'B' => self.radix_text(n, 1, false),
            _ if is_unsigned => self.integer(&Ty::con("uint64"), n),
            _ => p1(P::IntToStr, n),
        }
    }

    /// The value `x` as `to` writes it, with the width `w` and the precision `p`. The program
    /// says `place` when it stops.
    fn placeholder(
        &mut self,
        place: &str,
        to: &Placeholder,
        x: TypedExpr,
        w: Option<FrontendExpr>,
        p: Option<FrontendExpr>,
    ) -> Result<FrontendExpr, String> {
        let is_float = matches!(to.kind, 'e' | 'E' | 'f' | 'F' | 'g' | 'G');
        let is_shortest = match to.kind {
            'g' | 'G' => matches!(to.precision, Count::Argument | Count::Literal(0)),
            kind => x.is_float && matches!(kind, 'A' | 'O'),
        };
        if is_shortest {
            self.check_shortest(&format!("%{}", to.kind), &x)?;
        }
        let text = match to.kind {
            's' => x.expr,
            'c' => p1(P::CharToStr, x.expr),
            'b' => if_else(x.expr, str_lit("true"), str_lit("false")),
            'O' => self.string_of(&format!("%{}", to.kind), "<null>", x)?,
            // The width of `%A` is that of a line, and the precision is the number of parts.
            'A' => {
                let is_default = !to.zero
                    && matches!(to.width, Count::None)
                    && matches!(to.precision, Count::None);
                return self.structured_text(x, to.prefix == "+", is_default);
            }
            _ => {
                let value = self.fresh.fresh("_value");
                let v = || var(&value);
                // Only a floating point number has the type of `%f`.
                let mut is_unsigned = false;
                let (d, finite, positive) = if is_float {
                    let d = match x.expr {
                        FrontendExpr::IntLit(_) => p1(P::IntToFloat, x.expr),
                        d => d,
                    };
                    let finite = p2(P::FEq, p2(P::FSub, v(), v()), float_lit(0.0));
                    (d, finite, p2(P::FLe, float_lit(0.0), v()))
                } else {
                    let (n, unsigned) = self.integer_value(place, to.kind, x)?;
                    is_unsigned = unsigned;
                    let positive = if unsigned {
                        bool_lit(true)
                    } else {
                        p2(P::Le, int(0), v())
                    };
                    (n, bool_lit(true), positive)
                };
                let text = if is_float {
                    self.format_float(to.kind, v(), p.unwrap_or_else(|| int(6)))
                } else {
                    self.integer_text(to.kind, is_unsigned, v())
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

    /// The call of `printf`, `printfn` or `sprintf` at `node` with all of its arguments, or `None`
    /// for another name.
    pub(super) fn format_call(
        &mut self,
        node: &CstNode,
        name: &str,
        args: &[TypedExpr],
    ) -> Result<Option<TypedExpr>, String> {
        if !PRINTERS.contains(&name) {
            return Ok(None);
        }
        let place = format!(
            "{}:{}:{}",
            self.file, node.span.start.line, node.span.start.column
        );
        let text = self
            .format_args(&place, args)
            .map_err(|why| error_at(node, &why))?;
        Ok(Some(match name {
            "sprintf" => TypedExpr::string(text),
            "printf" => TypedExpr::scalar(rt_putstr(text)),
            _ => TypedExpr::scalar(rt_println(text, &mut self.fresh)),
        }))
    }

    /// The function that the call `path args` gives when `path` is one of [`PRINTERS`] and
    /// `args` are not all of the arguments of the format. `ty` is the type of the function.
    pub(super) fn partial_format(
        &mut self,
        node: &CstNode,
        path: &[String],
        args: &[TypedExpr],
        ty: Option<Ty>,
        env: &BTreeMap<String, Binding>,
    ) -> Result<Option<TypedExpr>, String> {
        let name = match path {
            [name] if !env.contains_key(name) && self.lookup_own(name).is_none() => name,
            [module, name] if module == "Printf" && !env.contains_key(module) => name,
            _ => return Ok(None),
        };
        let Some((first, given)) = args.split_first() else {
            return Ok(None);
        };
        let FrontendExpr::StrLit(format) = &first.expr else {
            return Ok(None);
        };
        if self.is_stdlib_unit || !PRINTERS.contains(&name.as_str()) {
            return Ok(None);
        }
        let kinds = arguments(format).map_err(|why| error_at(node, &why))?;
        let missing = kinds.get(given.len()..).unwrap_or_default();
        if missing.is_empty() {
            return Ok(None);
        }
        // The arguments that are given are computed once, before the function is called.
        let mut values = vec![first.clone()];
        let mut bound = Vec::new();
        for x in given {
            let mut x = x.clone();
            if !matches!(x.expr, FrontendExpr::IntLit(_)) {
                let given = self.fresh.fresh("_given");
                bound.push((given.clone(), std::mem::replace(&mut x.expr, var(given))));
            }
            values.push(x);
        }
        let mut params = Vec::new();
        let mut rest = ty;
        for &kind in missing {
            let mut known = None;
            if let Some(Ty::Pi { dom, cod, .. }) = rest {
                known = Some(*dom);
                rest = Some(*cod);
            } else {
                rest = None;
            }
            let ty = known
                .or_else(|| argument_type(kind))
                .ok_or_else(|| error_at(node, &undetermined(&format!("%{kind}"))))?;
            let param = self.fresh.fresh("_shown");
            values.push(TypedExpr::scalar(var(&param)).of_type(&ty));
            params.push(param);
        }
        let shown = self.builtin_call(node, std::slice::from_ref(name), values)?;
        let scope: BTreeSet<String> = bound.iter().map(|(name, _)| name.clone()).collect();
        let function = self.lift_closure(params, shown.expr, &scope);
        let function = bound
            .into_iter()
            .rev()
            .fold(function, |body, (name, value)| let_in(name, value, body));
        Ok(Some(TypedExpr::scalar(function)))
    }

    /// The text of the call `sprintf args`, whose first argument is the format. The program says
    /// `place` when it stops.
    fn format_args(&mut self, place: &str, args: &[TypedExpr]) -> Result<FrontendExpr, String> {
        let Some((first, rest)) = args.split_first() else {
            return Ok(str_lit(""));
        };
        let FrontendExpr::StrLit(ref format) = first.expr else {
            if rest.is_empty() {
                return Ok(first.expr.clone());
            }
            return Err("unsupported format that is not a literal".to_owned());
        };
        let mut values = rest.iter().cloned();
        let mut parts = Vec::new();
        for piece in parse(format)? {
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
            let Some(x) = values.next() else {
                return Err("a format has fewer arguments than conversions".to_owned());
            };
            parts.push(self.placeholder(place, &to, x, w, p)?);
        }
        if values.next().is_some() {
            return Err("a format has more arguments than conversions".to_owned());
        }
        Ok(parts
            .into_iter()
            .reduce(append)
            .unwrap_or_else(|| str_lit("")))
    }
}
