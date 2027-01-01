//! The literals that depend on what is next to them when `MagicHash` is on (ADR 0204).
//!
//! The grammar cannot look at the character before a `-`, and it reads every file in the same
//! way. So the source text gets a one-byte mark in place of the `-` of `-1#` and of the `#`
//! after a character or a fraction, and the tree gets the characters back. No place in the
//! text moves.

use crate::extensions::{
    block_comment_end, char_end, is_line_comment, is_op_char, line_end, string_end,
};
use mimoid_lang_common::peghs::CstNode;

const NEGATIVE: char = '\u{1}';
const HASH: char = '\u{2}';
const IMPLICIT: char = '\u{3}';

/// Marks the literals of `src`, a file with `MagicHash`.
#[cfg(test)]
fn mark(src: &str) -> String {
    mark_tokens(src, true, false)
}

/// Marks extension-dependent lexical items without changing source offsets.
pub(crate) fn mark_tokens(src: &str, magic_hash: bool, implicit_params: bool) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    // Whether the text just before `i` ends a term.
    let mut after_term = false;
    while i < src.len() {
        let was_after_term = std::mem::take(&mut after_term);
        let mut hashes = 0;
        let mut end;
        if is_line_comment(bytes, i) {
            end = line_end(src, i);
        } else if bytes[i..].starts_with(b"{-") {
            end = block_comment_end(src, i);
        } else if bytes[i] == b'"' {
            end = string_end(bytes, i);
            end += usize::from(bytes.get(end) == Some(&b'#'));
            after_term = true;
        } else if bytes[i] == b'\'' {
            end = char_end(src, i);
            after_term = end > i + 1;
            hashes = usize::from(after_term && bytes.get(end) == Some(&b'#'));
        } else if bytes[i].is_ascii_digit() {
            let number = scan_number(&src[i..]);
            end = i + number.len;
            if number.is_fraction {
                hashes = number.hashes;
            } else {
                end += number.hashes;
            }
            after_term = true;
        } else if is_op_char(bytes[i]) {
            end = i + bytes[i..].iter().take_while(|b| is_op_char(**b)).count();
            if implicit_params
                && &src[i..end] == "?"
                && bytes
                    .get(end)
                    .is_some_and(|b| b.is_ascii_lowercase() || *b == b'_')
            {
                out.push(IMPLICIT);
                i = end;
                continue;
            }
            let number = scan_number(&src[end..]);
            let is_literal = if number.is_fraction {
                number.hashes > 0
            } else {
                number.hashes == 1
            };
            if magic_hash && &src[i..end] == "-" && !was_after_term && is_literal {
                out.push(NEGATIVE);
                i = end;
                continue;
            }
        } else {
            let first = src[i..].chars().next().unwrap();
            end = i + first.len_utf8();
            if first.is_alphabetic() || first == '_' {
                let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '\'' | '#');
                end = i + src[i..].find(|c| !is_part(c)).unwrap_or(src.len() - i);
                after_term = true;
            } else {
                after_term = matches!(first, ')' | ']' | '}');
            }
        }
        if !magic_hash {
            hashes = 0;
        }
        out.push_str(&src[i..end]);
        out.extend(std::iter::repeat_n(HASH, hashes));
        i = end + hashes;
    }
    out
}

#[derive(Default)]
struct Number {
    /// Without the hashes.
    len: usize,
    hashes: usize,
    is_fraction: bool,
}

/// The number at the start of `s`, as `IntTok` and `FloatTok` of the grammar read it. The
/// length is 0 when there is none. A hexadecimal fraction has no unboxed form.
fn scan_number(s: &str) -> Number {
    let radix = match s.get(..2) {
        Some("0x" | "0X") => 16,
        Some("0o" | "0O") => 8,
        Some("0b" | "0B") => 2,
        _ => 10,
    };
    let mut is_fraction = false;
    let mut end = if radix == 10 {
        None
    } else {
        scan_digits(s, 2, radix)
    };
    if end.is_none() && s.starts_with(|c: char| c.is_ascii_digit()) {
        end = scan_digits(s, 0, 10);
        if let Some(whole) = end {
            let places = scan_places(s, whole);
            let exponent = scan_exponent(s, places.unwrap_or(whole));
            end = exponent.or(places).or(end);
            is_fraction = end > Some(whole);
        }
    }
    let len = end.unwrap_or(0);
    let hashes = match end {
        Some(len) => s[len..].bytes().take(2).take_while(|b| *b == b'#').count(),
        None => 0,
    };
    Number {
        len,
        hashes,
        is_fraction,
    }
}

/// The end of the digits from `at`, which `_` may separate or precede.
fn scan_digits(s: &str, at: usize, radix: u32) -> Option<usize> {
    let rest = &s[at..];
    let run = rest.trim_start_matches(|c: char| c == '_' || c.is_digit(radix));
    let digits = rest[..rest.len() - run.len()].trim_end_matches('_');
    (!digits.is_empty()).then_some(at + digits.len())
}

/// The end of the point at `at` and the digits after it.
fn scan_places(s: &str, at: usize) -> Option<usize> {
    let digits = s[at..].strip_prefix('.')?;
    let starts = digits.starts_with(|c: char| c.is_ascii_digit());
    starts.then(|| scan_digits(s, at + 1, 10)).flatten()
}

fn scan_exponent(s: &str, at: usize) -> Option<usize> {
    let e = s[at..].trim_start_matches('_').strip_prefix(['e', 'E'])?;
    let digits = e.strip_prefix(['+', '-']).unwrap_or(e);
    let starts = digits.starts_with(|c: char| c.is_ascii_digit());
    let start = s.len() - digits.len();
    starts.then(|| scan_digits(s, start, 10)).flatten()
}

/// Puts the characters back in the literals of a tree of marked text.
pub fn unmark(node: &mut CstNode) {
    if matches!(
        node.kind.as_str(),
        "IntLit" | "FloatLit" | "CharLit" | "ImplicitName"
    ) {
        unmark_tokens(node);
    } else {
        node.children.iter_mut().for_each(unmark);
    }
}

fn unmark_tokens(node: &mut CstNode) {
    if node.text.contains([NEGATIVE, HASH, IMPLICIT]) {
        node.text = unmark_text(&node.text);
    }
    node.children.iter_mut().for_each(unmark_tokens);
}

/// Puts the characters back in a message about marked text.
pub fn unmark_text(s: &str) -> String {
    s.replace(NEGATIVE, "-")
        .replace(HASH, "#")
        .replace(IMPLICIT, "?")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0204_i5_only_a_minus_that_starts_a_literal_is_marked() {
        let shown = |src: &str| mark(src).replace(NEGATIVE, "N").replace(HASH, "H");
        for (src, expected) in [
            ("f -1#", "f N1#"),
            ("-1# -> (-0x1#)", "N1# -> (N0x1#)"),
            ("[-1#,-2#;-3#]", "[N1#,N2#;N3#]"),
            ("(#-1# #)", "(#-1# #)"),
            ("n-1#", "n-1#"),
            ("n# -1#", "n# N1#"),
            (
                "n#-1# x'-1# (n)-1# [n]-1# r{a=n}-1#",
                "n#-1# x'-1# (n)-1# [n]-1# r{a=n}-1#",
            ),
            ("2#-1# 'a'#-1# \"a\"#-1#", "2#-1# 'a'H-1# \"a\"#-1#"),
            ("n - 1# +-1# \\x->-1#", "n - 1# +-1# \\x->-1#"),
            ("-1 -1.5 -1##", "-1 -1.5 -1##"),
            ("-1.5## -1.5e-3# 2.0# 2.0###", "N1.5HH N1.5e-3H 2.0H 2.0HH#"),
            (
                "-1_0# -0b1_1# -1_0.5_0## -1e3## -1_e-3#",
                "N1_0# N0b1_1# N1_0.5_0HH N1e3HH N1_e-3H",
            ),
            ("-0x1e3# -1_ -1.x# 1e#", "N0x1e3# -1_ -1.x# 1e#"),
            ("'#'# '\\''# 'a", "'#'H '\\''H 'a"),
            (
                "-- -1#\n{- -1# {- -1# -} -}-1#",
                "-- -1#\n{- -1# {- -1# -} -}N1#",
            ),
            ("\" -1#\" \"\\\" -1#\"", "\" -1#\" \"\\\" -1#\""),
            ("é-1# é -1#", "é-1# é N1#"),
        ] {
            assert_eq!(shown(src), expected);
            assert_eq!(unmark_text(&mark(src)), src);
        }
    }
}
