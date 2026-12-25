//! The formats of `f"…"` (ADR 0313).

use super::{LowerCtx, TypedExpr};
use crate::typeck::infer::{BIG_INT, is_integral, is_real};
use mimoid::frontend_ir::{FrontendExpr, PrimOp};
use mimoid_lang_common::escape;
use mimoid_lang_common::ir::{app, bind, if_else, int, prim, str_lit, var};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;

/// A piece of an interpolated string.
pub(super) enum Piece<'a> {
    Text(String, &'a CstNode),
    Value(TypedExpr, &'a CstNode),
}

/// The flags in the order of their bits in `scala.runtime.Format`.
const FLAGS: &str = "-0+ (,";
const LEFT: i64 = 1;
const ZEROS: i64 = 2;
const PLUS: i64 = 4;
const SPACE: i64 = 8;

/// `%[flags][width][.precision]conversion`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Format {
    conversion: char,
    flags: i64,
    width: Option<i64>,
    precision: Option<i64>,
}

const STRING: Format = Format {
    conversion: 's',
    flags: 0,
    width: None,
    precision: None,
};

fn invalid(format: &str) -> String {
    format!("invalid format `{format}`")
}

fn number(digits: &str) -> Result<Option<i64>, ()> {
    if digits.is_empty() {
        return Ok(None);
    }
    digits
        .parse::<i32>()
        .map(|n| Some(n.into()))
        .map_err(|_| ())
}

/// The format at the start of `text`, which starts with `%`, and what follows it.
fn read(text: &str) -> Result<(Format, &str), String> {
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = &text[1..];
    // `%1$s` and `%<s` name another value, and `#` is another form of the value.
    let is_index = rest[digits(rest)..].starts_with('$') && !rest.starts_with('$');
    let after_flags = rest.trim_start_matches(|c| FLAGS.contains(c) || c == '#' || c == '<');
    let written = &rest[..rest.len() - after_flags.len()];
    let after_width = &after_flags[digits(after_flags)..];
    let width = &after_flags[..after_flags.len() - after_width.len()];
    let after_point = after_width.strip_prefix('.');
    let after_all = after_point.map_or(after_width, |s| &s[digits(s)..]);
    let precision = after_point.map(|s| &s[..s.len() - after_all.len()]);
    let Some(conversion) = after_all.chars().next() else {
        return Err(invalid(text));
    };
    let rest = &after_all[conversion.len_utf8()..];
    let all = &text[..text.len() - rest.len()];
    let invalid = || invalid(all);
    if is_index {
        return Err(format!(
            "unsupported format `{}$`",
            &text[..=digits(&text[1..])]
        ));
    }
    if written.contains(['#', '<']) || "SCBEGhHaAtT".contains(conversion) {
        return Err(format!("unsupported format `{all}`"));
    }
    let mut flags = 0;
    for bit in written.chars().filter_map(|c| FLAGS.find(c)) {
        if flags & (1 << bit) != 0 {
            return Err(invalid());
        }
        flags |= 1 << bit;
    }
    let width = number(width).map_err(|()| invalid())?;
    if precision == Some("") {
        return Err(invalid());
    }
    let precision = number(precision.unwrap_or_default()).map_err(|()| invalid())?;
    let both = |a: i64, b: i64| flags & a != 0 && flags & b != 0;
    let allowed = match conversion {
        'd' | 'f' | 'g' => FLAGS,
        'e' => "-0+ (",
        'x' | 'X' | 'o' => "-0",
        's' | 'b' | 'c' | '%' => "-",
        'n' => "",
        _ => return Err(invalid()),
    };
    let fits = written.chars().all(|c| allowed.contains(c))
        && !both(LEFT, ZEROS)
        && !both(PLUS, SPACE)
        && (width.is_some() || flags & (LEFT | ZEROS) == 0)
        && (width.is_none() || conversion != 'n')
        && (precision.is_none() || "fegsb".contains(conversion));
    if !fits {
        return Err(invalid());
    }
    let format = Format {
        conversion,
        flags,
        width,
        precision,
    };
    Ok((format, rest))
}

/// `text`, which follows no value, with `%%` and `%n` read.
fn plain(mut text: &str) -> Result<String, String> {
    let mut out = String::new();
    while let Some(at) = text.find('%') {
        out.push_str(&text[..at]);
        let (format, rest) = read(&text[at..])?;
        match format.conversion {
            '%' => {
                let width = usize::try_from(format.width.unwrap_or(0)).unwrap_or(0);
                out.push_str(&if format.flags & LEFT != 0 {
                    format!("{:<width$}", '%')
                } else {
                    format!("{:>width$}", '%')
                });
            }
            'n' => out.push('\n'),
            _ => return Err(invalid(&text[at..text.len() - rest.len()])),
        }
        text = rest;
    }
    out.push_str(text);
    Ok(out)
}

fn call(name: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    let module = ModulePath::from_dotted("scala.runtime.Format");
    app(qualified_symbol(&module, name), args)
}

impl LowerCtx {
    /// The parts of `f"…"`.
    pub(super) fn formatted(
        &mut self,
        pieces: Vec<Piece<'_>>,
    ) -> Result<Vec<FrontendExpr>, String> {
        let mut parts = Vec::new();
        let mut pieces = pieces.into_iter().peekable();
        while let Some(piece) = pieces.next() {
            let (value, node) = match piece {
                Piece::Text(text, node) => {
                    let text = plain(&text).map_err(|e| escape::at(node, &e))?;
                    parts.push(str_lit(text));
                    continue;
                }
                Piece::Value(value, node) => (value, node),
            };
            let mut format = STRING;
            let mut written = "%s".to_owned();
            if let Some(Piece::Text(text, at)) = pieces.peek_mut()
                && text.starts_with('%')
            {
                let (found, rest) = read(text).map_err(|e| escape::at(at, &e))?;
                if found.conversion == '%' && found.width.is_some() {
                    // Scala leaves the value out of the text.
                    let all = &text[..text.len() - rest.len()];
                    return Err(escape::at(at, &format!("unsupported format `{all}`")));
                }
                if !matches!(found.conversion, '%' | 'n') {
                    format = found;
                    written = text[..text.len() - rest.len()].to_owned();
                    *text = rest.to_owned();
                }
            }
            parts.push(self.format(value, format, &written, node)?);
        }
        Ok(parts)
    }

    fn format(
        &mut self,
        value: TypedExpr,
        format: Format,
        written: &str,
        node: &CstNode,
    ) -> Result<FrontendExpr, String> {
        let Format {
            conversion, flags, ..
        } = format;
        let width = || int(format.width.unwrap_or(0));
        let padded = |s: FrontendExpr| match format.width {
            Some(_) => call("pad", vec![s, int(flags), width()]),
            None => s,
        };
        let ty = value.known_type();
        let name = ty.head_con().unwrap_or_default().to_owned();
        // A format fits no type parameter: the program is wrong in Scala.
        let is_unknown =
            matches!(ty, Ty::Undetermined | Ty::Var(_)) && !super::is_not_scalar(&value);
        let is_big = value.class_sym.as_deref() == Some(BIG_INT);
        let mismatch = || Err(escape::at(node, &invalid(written)));
        let undetermined = format!("cannot determine the type for `%{conversion}`");
        let undetermined = escape::at(node, &undetermined);
        if name == "Null" && conversion != 'c' {
            let text = if conversion == 'b' { "false" } else { "null" };
            return Ok(padded(str_lit(text)));
        }
        Ok(match conversion {
            's' | 'b' => {
                if conversion == 'b' && is_unknown {
                    return Ok(self.stop(&undetermined));
                }
                if conversion == 'b' && name != "Boolean" {
                    return mismatch();
                }
                let text = self.text(value);
                padded(match format.precision {
                    Some(n) => call("cut", vec![text, int(n)]),
                    None => text,
                })
            }
            'c' | 'd' if is_unknown => return Ok(self.stop(&undetermined)),
            'c' => {
                if !is_unknown && !["Char", "Byte", "Short", "Int"].contains(&&name[..]) {
                    return mismatch();
                }
                padded(prim(PrimOp::CharToStr, vec![value.expr]))
            }
            'd' => {
                if !(is_unknown || is_big || is_integral(&ty)) {
                    return mismatch();
                }
                let text = if is_big {
                    self.text(value)
                } else {
                    prim(PrimOp::IntToStr, vec![value.expr])
                };
                if format.width.is_none() && flags == 0 {
                    return Ok(text);
                }
                call("decimal", vec![text, int(flags), width()])
            }
            'x' | 'X' | 'o' => {
                if is_big {
                    let err = format!("unsupported format `%{conversion}`");
                    return Err(escape::at(node, &err));
                }
                if !(is_unknown || is_integral(&ty)) {
                    return mismatch();
                }
                let mask = |bits| 1_i64.checked_shl(bits).map_or(-1, |n| n - 1);
                let mask = match &name[..] {
                    "Byte" => mask(8),
                    "Short" => mask(16),
                    "Int" => mask(32),
                    // A `Char` is not negative, and a `Long` has all bits.
                    _ => -1,
                };
                let bits = if conversion == 'o' { 3 } else { 4 };
                let letter = if conversion == 'X' { 'A' } else { 'a' };
                let stop = self.stop(&undetermined);
                bind(&mut self.fresh, value.expr, |_, n| {
                    let masked = prim(PrimOp::BitAnd, vec![var(n), int(mask)]);
                    let letter = int(i64::from(u32::from(letter)));
                    let text = call(
                        "radix",
                        vec![masked, int(bits), letter, int(flags), width()],
                    );
                    if is_unknown {
                        // default: a negative number has the bits of its type
                        if_else(prim(PrimOp::Lt, vec![var(n), int(0)]), stop, text)
                    } else {
                        text
                    }
                })
            }
            _ => {
                let real = if value.is_float || is_real(&ty) {
                    value.expr
                } else if is_integral(&ty) {
                    prim(PrimOp::IntToFloat, vec![value.expr])
                } else if is_unknown {
                    return Ok(self.stop(&undetermined));
                } else {
                    return mismatch();
                };
                let kind = int(i64::from(u32::from(conversion)));
                let precision = int(format.precision.unwrap_or(6));
                call("real", vec![real, kind, precision, int(flags), width()])
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0313_i2_formats_are_checked_as_in_scala() {
        let error = |text: &str| read(text).map(|_| ()).unwrap_err();
        for text in [
            "%q", "%+x", "%(x", "%,x", "% x", "%.2d", "%.2c", "%5n", "%05c", "%05s", "%+s", "%i",
            "%-x", "%0d", "%-05d", "%-0d", "%((d", "%--5d", "%+ d", "%,e", "%-f", "%.f", "%", "%5",
        ] {
            assert_eq!(error(text), format!("invalid format `{text}`"));
        }
        for text in ["%#x", "%<s", "%S", "%h", "%a", "%E", "%tY"] {
            assert!(error(text).starts_with("unsupported format `%"), "{text}");
        }
        assert_eq!(error("%1$s"), "unsupported format `%1$`");
        assert_eq!(
            read("%-10.2f|"),
            Ok((
                Format {
                    conversion: 'f',
                    flags: LEFT,
                    width: Some(10),
                    precision: Some(2),
                },
                "|"
            ))
        );
        assert_eq!(plain("100%%%n%5%|"), Ok("100%\n    %|".to_owned()));
        assert_eq!(plain("a%d"), Err("invalid format `%d`".to_owned()));
    }
}
