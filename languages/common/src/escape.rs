//! The escapes of the character and string literals of each language.
//!
//! The input is the text between the quotes. The result is the code points of the literal: a
//! surrogate that has no partner is kept as it is, since a character literal may be one. OCaml
//! gives bytes. An escape that the language refuses is an error.

use crate::peghs::CstNode;
use std::iter::Peekable;
use std::str::Chars;

type Input<'a> = Peekable<Chars<'a>>;

fn invalid(what: &str) -> String {
    format!("invalid escape `\\{what}`")
}

/// The number that exactly `count` digits write.
fn digits(chars: &mut Input<'_>, radix: u32, count: usize, name: &str) -> Result<u32, String> {
    let mut n = 0;
    for _ in 0..count {
        let digit = chars.next().and_then(|c| c.to_digit(radix));
        n = n * radix + digit.ok_or_else(|| invalid(name))?;
    }
    Ok(n)
}

/// The number that all digits from here on write, and how many they are.
fn all_digits(chars: &mut Input<'_>, radix: u32) -> (Option<u32>, usize) {
    let mut n = Some(0_u32);
    let mut count = 0;
    while let Some(d) = chars.peek().and_then(|c| c.to_digit(radix)) {
        chars.next();
        count += 1;
        n = n
            .and_then(|n| n.checked_mul(radix))
            .and_then(|n| n.checked_add(d));
    }
    (n, count)
}

fn skip(chars: &mut Input<'_>, set: &[char]) {
    while chars.peek().is_some_and(|c| set.contains(c)) {
        chars.next();
    }
}

fn scalar(n: u32, name: &str) -> Result<u32, String> {
    char::from_u32(n)
        .map(u32::from)
        .ok_or_else(|| format!("{}: {n:X} is not a Unicode scalar value", invalid(name)))
}

/// Join the halves of each surrogate pair, as UTF-16 does.
fn join_surrogates(units: Vec<u32>) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::with_capacity(units.len());
    for u in units {
        match out.last_mut() {
            Some(high) if (0xD800..0xDC00).contains(high) && (0xDC00..0xE000).contains(&u) => {
                *high = 0x10000 + ((*high - 0xD800) << 10) + (u - 0xDC00);
            }
            _ => out.push(u),
        }
    }
    out
}

/// The message `e` with the place of the literal `token`.
#[must_use]
pub fn at(token: &CstNode, e: &str) -> String {
    let start = &token.span.start;
    format!("{}:{}: {e}", start.line, start.column)
}

/// The code points as text.
///
/// # Errors
///
/// A surrogate has no form in UTF-8.
pub fn text(codes: Vec<u32>) -> Result<String, String> {
    codes
        .into_iter()
        .map(|c| {
            char::from_u32(c).ok_or_else(|| format!("a string cannot hold the surrogate {c:X}"))
        })
        .collect()
}

/// The code points as text, with U+FFFD for a surrogate that has no partner. F# and Koka do this in
/// a string literal.
#[must_use]
pub fn lossy_text(codes: &[u32]) -> String {
    codes
        .iter()
        .map(|c| char::from_u32(*c).unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// The code of a character literal.
///
/// # Errors
///
/// The literal does not hold exactly one character.
pub fn single(codes: &[u32]) -> Result<i64, String> {
    match codes {
        [c] => Ok(i64::from(*c)),
        _ => Err("a character literal holds one character".to_owned()),
    }
}

fn push_byte(out: &mut Vec<u8>, c: char, latin1: bool) {
    match u8::try_from(u32::from(c)) {
        Ok(b) if latin1 => out.push(b),
        _ => out.extend(c.to_string().into_bytes()),
    }
}

/// The bytes of source text without escapes. In a file read as Latin-1 each character is one byte.
#[must_use]
pub fn bytes(text: &str, latin1: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    text.chars().for_each(|c| push_byte(&mut out, c, latin1));
    out
}

/// Whether `{`, hexadecimal digits and `}` follow.
fn has_code_point(chars: &Input<'_>) -> bool {
    let mut rest = chars.clone();
    rest.next() == Some('{') && all_digits(&mut rest, 16).1 > 0 && rest.next() == Some('}')
}

/// The bytes of an OCaml literal (`parsing/lexer.mll`). In a file read as Latin-1 each character
/// is one byte.
///
/// # Errors
///
/// `\ddd` above 255, or `\u{..}` that is not a scalar value.
pub fn ocaml(inner: &str, latin1: bool) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            push_byte(&mut out, c, latin1);
            continue;
        }
        let byte = match chars.next() {
            Some('n') => b'\n',
            Some('r') => b'\r',
            Some('t') => b'\t',
            Some('b') => 8,
            Some(c @ ('\\' | '"' | '\'' | ' ')) => c as u8,
            Some(d @ ('0'..='9' | 'o' | 'x')) => {
                let mut rest = chars.clone();
                let read = match d {
                    'o' => digits(&mut rest, 8, 3, "o"),
                    'x' => digits(&mut rest, 16, 2, "x"),
                    _ => {
                        digits(&mut rest, 10, 2, "ddd").map(|n| u32::from(d as u8 - b'0') * 100 + n)
                    }
                };
                if let Ok(n) = read {
                    chars = rest;
                    let shown = if d == 'o' {
                        format!("o{n:o}")
                    } else {
                        format!("{n}")
                    };
                    u8::try_from(n).map_err(|_| format!("{}: above 255", invalid(&shown)))?
                } else {
                    // Too few digits make an unknown escape.
                    out.push(b'\\');
                    d as u8
                }
            }
            Some('u') if has_code_point(&chars) => {
                chars.next();
                let (n, count) = all_digits(&mut chars, 16);
                chars.next();
                let n = n.filter(|_| count <= 6);
                let n = scalar(n.ok_or_else(|| invalid("u{"))?, "u{")?;
                let c = char::from_u32(n).unwrap_or_default();
                out.extend(c.to_string().into_bytes());
                continue;
            }
            Some('\r' | '\n') => {
                skip(&mut chars, &['\r', '\n']);
                skip(&mut chars, &[' ', '\t']);
                continue;
            }
            // OCaml warns, and keeps the backslash.
            other => {
                out.push(b'\\');
                if let Some(c) = other {
                    push_byte(&mut out, c, latin1);
                }
                continue;
            }
        };
        out.push(byte);
    }
    Ok(out)
}

/// A Koka literal (`src/Syntax/Lexer.x`).
///
/// # Errors
///
/// An escape that Koka does not have.
pub fn koka(inner: &str) -> Result<Vec<u32>, String> {
    let mut out = Vec::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        let code = if c == '\\' {
            match chars.next() {
                Some('n') => 10,
                Some('r') => 13,
                Some('t') => 9,
                Some(c @ ('\\' | '"' | '\'')) => u32::from(c),
                Some('x') => digits(&mut chars, 16, 2, "x")?,
                Some('u') => digits(&mut chars, 16, 4, "u")?,
                Some('U') => match digits(&mut chars, 16, 6, "U")? {
                    n if n > 0x10FFFF => {
                        return Err(format!("{}: {n:X} is too large", invalid("U")));
                    }
                    n => n,
                },
                other => return Err(invalid(&other.map(String::from).unwrap_or_default())),
            }
        } else {
            u32::from(c)
        };
        out.push(code);
    }
    Ok(out)
}

/// A Scala 3 literal, or a part of an interpolated string other than `raw`.
///
/// # Errors
///
/// An escape that Scala does not have.
pub fn scala(inner: &str) -> Result<Vec<u32>, String> {
    let mut out = Vec::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        let code = if c == '\\' {
            match chars.next() {
                Some('b') => 8,
                Some('t') => 9,
                Some('n') => 10,
                Some('f') => 12,
                Some('r') => 13,
                Some('s') => 32,
                Some(c @ ('\\' | '"' | '\'')) => u32::from(c),
                Some('u') => {
                    skip(&mut chars, &['u']);
                    digits(&mut chars, 16, 4, "u")?
                }
                other => return Err(invalid(&other.map(String::from).unwrap_or_default())),
            }
        } else {
            u32::from(c)
        };
        out.push(code);
    }
    Ok(join_surrogates(out))
}

/// An F# literal between single `"` or `'` (`src/Compiler/lex.fsl`).
///
/// # Errors
///
/// `\U` above 10FFFF, or an escape in a character literal that F# does not have. A character
/// literal is one UTF-16 unit.
pub fn fsharp(inner: &str, character: bool) -> Result<Vec<u32>, String> {
    let mut out = Vec::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(u32::from(c));
            continue;
        }
        let mut rest = chars.clone();
        let code = match chars.next() {
            Some('a') => Ok(7),
            Some('b') => Ok(8),
            Some('t') => Ok(9),
            Some('n') => Ok(10),
            Some('v') => Ok(11),
            Some('f') => Ok(12),
            Some('r') => Ok(13),
            Some(c @ ('\\' | '"' | '\'')) => Ok(u32::from(c)),
            // F# warns about a number above 255, and takes the low byte.
            Some(d) if d.is_ascii_digit() => digits(&mut chars, 10, 2, "ddd").and_then(|n| match d
                .to_digit(10)
                .unwrap_or(0)
                * 100
                + n
            {
                n if character && n > 255 => Err(format!("{}: above 255", invalid(&n.to_string()))),
                n => Ok(n % 256),
            }),
            Some('x') => digits(&mut chars, 16, 2, "x"),
            Some('u') => digits(&mut chars, 16, 4, "u"),
            Some('U') => match digits(&mut chars, 16, 8, "U") {
                Ok(n) if n > if character { 0xFFFF } else { 0x10FFFF } => {
                    return Err(format!("{}: {n:X} is too large", invalid("U")));
                }
                Ok(n) => Ok(n),
                Err(e) => Err(e),
            },
            Some('\r' | '\n') if !character => {
                // One line end, then the blanks of the next line.
                if rest.peek() == Some(&'\r') && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                skip(&mut chars, &[' ', '\t']);
                continue;
            }
            other => Err(invalid(&other.map(String::from).unwrap_or_default())),
        };
        match code {
            Ok(code) => out.push(code),
            Err(e) if character => return Err(e),
            // In a string the backslash of an unknown escape is a character.
            Err(_) => {
                chars = rest;
                out.push(u32::from('\\'));
            }
        }
    }
    Ok(join_surrogates(out))
}

/// An Idris 2 literal opened with `hashes` times `#` (`src/Parser/Support/Escaping.idr`).
#[must_use]
pub fn idris(inner: &str, hashes: usize) -> Vec<u32> {
    let marks = "#".repeat(hashes);
    let mut out = Vec::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' || !chars.clone().collect::<String>().starts_with(&marks) {
            out.push(u32::from(c));
            continue;
        }
        chars.by_ref().take(hashes).for_each(drop);
        // `cast` from a number that is no scalar value gives the character 0.
        let cast = |n: Option<u32>| n.and_then(char::from_u32).map_or(0, u32::from);
        let code = match chars.peek().copied() {
            Some('a') => 7,
            Some('b') => 8,
            Some('t') => 9,
            Some('n') => 10,
            Some('v') => 11,
            Some('f') => 12,
            Some('r') => 13,
            Some(c @ ('\\' | '"' | '\'')) => u32::from(c),
            Some('&' | '\n') => {
                chars.next();
                continue;
            }
            Some(c @ ('x' | 'o')) => {
                chars.next();
                let (n, count) = all_digits(&mut chars, if c == 'x' { 16 } else { 8 });
                if count > 0 {
                    out.push(cast(n));
                }
                continue;
            }
            Some(c) if c.is_ascii_digit() => {
                out.push(cast(all_digits(&mut chars, 10).0));
                continue;
            }
            Some(c) => {
                chars.next();
                match crate::ir::match_haskell_ascii_escape(c, &mut chars) {
                    Some(c) => out.push(u32::from(c)),
                    None => out.push(u32::from(c)),
                }
                continue;
            }
            None => continue,
        };
        chars.next();
        out.push(code);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(s: &str) -> Vec<u32> {
        s.chars().map(u32::from).collect()
    }

    #[test]
    fn ocaml_escapes_are_bytes() {
        let read = |s| ocaml(s, false);
        assert_eq!(
            read(r#"\\\"\'\n\t\b\r\ "#),
            Ok(b"\\\"'\n\t\x08\r ".to_vec())
        );
        assert_eq!(read(r"\001\0001\255"), Ok(vec![1, 0, b'1', 255]));
        assert_eq!(
            read(r"\o377\x7f\u{e9}é"),
            Ok(vec![255, 0x7f, 0xc3, 0xa9, 0xc3, 0xa9])
        );
        assert_eq!(read("a\\\n \t b"), Ok(b"ab".to_vec()));
        assert_eq!(read(r"\q"), Ok(b"\\q".to_vec()));
        // Too few digits, and braces without a number, are unknown escapes.
        for text in [
            r"\0", r"\12", r"\1a2", r"\x9", r"\xg0", r"\o18", r"\u", r"\u{}", r"\u{4",
        ] {
            assert_eq!(read(text), Ok(text.as_bytes().to_vec()), "{text}");
        }
        assert!(read(r"\o400").is_err());
        assert_eq!(ocaml("é", true), Ok(vec![0xe9]));
        assert!(read(r"\256").is_err());
        assert!(read(r"\u{d800}").is_err());
        assert!(read(r"\u{1234567}").is_err());
    }

    #[test]
    fn koka_escapes() {
        assert_eq!(koka(r#"\n\r\t\\\'\""#), Ok(codes("\n\r\t\\'\"")));
        assert_eq!(
            koka(r"\xe9\u00e9\U01F600"),
            Ok(codes("ééa").into_iter().take(2).chain([0x1F600]).collect())
        );
        assert_eq!(koka(r"\uD800"), Ok(vec![0xD800]));
        assert!(koka(r"\U110000").is_err());
        assert!(koka(r"\b").is_err());
    }

    #[test]
    fn scala_escapes() {
        assert_eq!(
            scala(r#"\b\t\n\f\r\"\'\\"#),
            Ok(codes("\x08\t\n\x0c\r\"'\\"))
        );
        assert_eq!(scala(r"\uuu0041\ud83d\ude00"), Ok(vec![0x41, 0x1F600]));
        assert_eq!(scala(r"\ud800"), Ok(vec![0xD800]));
        assert!(text(vec![0xD800]).is_err());
        assert!(scala(r"\q").is_err());
    }

    #[test]
    fn fsharp_escapes() {
        let read = |s| fsharp(s, false);
        assert_eq!(read(r"\a\b\t\n\v\f\r"), Ok(codes("\x07\x08\t\n\x0b\x0c\r")));
        assert_eq!(
            read(r"\065\xe9\u00e9\U0001F600"),
            Ok(vec![65, 0xe9, 0xe9, 0x1F600])
        );
        assert_eq!(read(r"\d\0\x1"), Ok(codes(r"\d\0\x1")));
        assert_eq!(read(r"\300"), Ok(vec![44]));
        assert_eq!(read("a\\\n   b"), Ok(codes("ab")));
        assert!(fsharp(r"\d", true).is_err());
        assert!(fsharp(r"\300", true).is_err());
        assert_eq!(read("a\\\n\n b"), Ok(codes("a\n b")));
        assert_eq!(
            read(r"\ud83d\ude00\ud800x"),
            Ok(vec![0x1F600, 0xD800, 0x78])
        );
        assert_eq!(lossy_text(&[0x1F600, 0xD800, 0x78]), "\u{1F600}\u{FFFD}x");
        assert_eq!(fsharp(r"\ud800", true), Ok(vec![0xD800]));
        assert!(fsharp(r"\U0001F600", true).is_err());
        assert!(read(r"\U00110000").is_err());
    }

    #[test]
    fn idris_escapes() {
        assert_eq!(idris(r"\a\b\t\n\v\f\r", 0), codes("\x07\x08\t\n\x0b\x0c\r"));
        assert_eq!(idris(r"\65\xe9\o101\&1", 0), vec![65, 0xe9, 0x41, 0x31]);
        assert_eq!(idris(r"\NUL\SOH\SO\DEL", 0), vec![0, 1, 14, 127]);
        assert_eq!(idris(r"\SOX\SP\q\xg\o9", 0), codes("\x0eX qg9"));
        assert_eq!(idris(r"\xD800\x110000\99999999999", 0), vec![0, 0, 0]);
        assert_eq!(idris(r"\n\#n", 1), codes("\\n\n"));
    }

    #[test]
    fn a_character_literal_holds_one_character() {
        assert_eq!(single(&[8]), Ok(8));
        assert!(single(&[]).is_err());
        assert!(single(&[1, 2]).is_err());
    }
}
