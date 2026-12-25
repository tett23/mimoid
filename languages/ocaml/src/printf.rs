//! The formats of `Printf` and `Format` (ADR 0256), read as `fmt_ebb_of_string` of ocaml/ocaml
//! `stdlib/camlinternalFormat.ml` reads them for the compiler (`legacy_behavior` is false).

/// The largest width or precision, `Sys.max_string_length` of a 64-bit OCaml.
const MAX_NUMBER: u64 = (1 << 57) - 9;

/// A part of a format. `Lit` holds all the characters up to the next part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FormatPart {
    Lit(String),
    Conv(Conversion),
    /// `@.` and `@\n` of `Format`.
    Newline,
    /// A conversion or an indication that stops the program, as it is written.
    Unsupported(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConversionKind {
    /// `symbol` is one of `duxXo`; `%i` is `%d`. `bits` is the width of the value.
    Int {
        symbol: char,
        bits: u32,
    },
    Str,
    CamlStr,
    Char,
    CamlChar,
    Bool,
    /// `symbol` is one of `feEgGFhH`.
    Float {
        symbol: char,
    },
    /// `%a`
    Custom,
    /// `%t`
    Continuation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Zeros,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Padding {
    None,
    Literal { side: Side, width: u64 },
    Argument { side: Side },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Precision {
    None,
    Literal(u64),
    Argument,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sign {
    Minus,
    Plus,
    Space,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Conversion {
    pub(crate) kind: ConversionKind,
    pub(crate) padding: Padding,
    pub(crate) precision: Precision,
    pub(crate) sign: Sign,
    /// `#`
    pub(crate) alternate: bool,
}

impl Conversion {
    /// The number of values the conversion takes.
    pub(crate) fn arity(&self) -> usize {
        usize::from(matches!(self.padding, Padding::Argument { .. }))
            + usize::from(self.precision == Precision::Argument)
            + if self.kind == ConversionKind::Custom {
                2
            } else {
                1
            }
    }
}

/// The parts of `format`, or `None` if OCaml rejects it. `indications` is set for `Format`,
/// where `@` starts an indication; `Printf` writes it as it is.
pub(crate) fn parse(format: &str, indications: bool) -> Option<Vec<FormatPart>> {
    let text: Vec<char> = format.chars().collect();
    let mut parts = Vec::new();
    let mut pos = 0;
    while let Some(&c) = text.get(pos) {
        pos += 1;
        let part = match c {
            '%' => {
                let (part, next) = conversion(&text, pos)?;
                pos = next;
                part
            }
            '@' if indications => {
                let (part, next) = indication(&text, pos);
                pos = next;
                part
            }
            _ => lit(c),
        };
        match (parts.last_mut(), part) {
            (Some(FormatPart::Lit(last)), FormatPart::Lit(more)) => last.push_str(&more),
            (_, part) => parts.push(part),
        }
    }
    parts.retain(|p| !matches!(p, FormatPart::Lit(s) if s.is_empty()));
    Some(parts)
}

/// Whether OCaml accepts `format`, for the tests.
#[must_use]
pub fn accepts(format: &str) -> bool {
    parse(format, false).is_some()
}

fn lit(c: char) -> FormatPart {
    FormatPart::Lit(c.to_string())
}

fn unsupported(text: &[char], from: usize, to: usize) -> FormatPart {
    FormatPart::Unsupported(text[from..to].iter().collect())
}

/// The indication after the `@` before `pos`, and where it ends.
fn indication(text: &[char], pos: usize) -> (FormatPart, usize) {
    let Some(&c) = text.get(pos) else {
        return (lit('@'), pos);
    };
    match c {
        '.' | '\n' => (FormatPart::Newline, pos + 1),
        '?' => (FormatPart::Lit(String::new()), pos + 1),
        '@' => (lit('@'), pos + 1),
        '%' if text.get(pos + 1) == Some(&'%') => (lit('%'), pos + 2),
        '%' => (lit('@'), pos),
        '[' | ']' | '{' | '}' | ',' | ' ' | ';' => (unsupported(text, pos - 1, pos + 1), pos + 1),
        '<' if let Some(end) = magic_size(text, pos + 1) => (unsupported(text, pos - 1, end), end),
        _ => (FormatPart::Lit(format!("@{c}")), pos + 1),
    }
}

/// Where the `5>` of `@<5>` ends.
fn magic_size(text: &[char], pos: usize) -> Option<usize> {
    let spaces = |mut p: usize| {
        while text.get(p) == Some(&' ') {
            p += 1;
        }
        p
    };
    let mut p = spaces(pos);
    if text.get(p) == Some(&'-') {
        p += 1;
    }
    let (end, _) = number(text, p).filter(|(end, _)| *end > p)?;
    let end = spaces(end);
    (text.get(end) == Some(&'>')).then_some(end + 1)
}

/// The number at `pos`, which may have no digits, and where it ends.
fn number(text: &[char], mut pos: usize) -> Option<(usize, u64)> {
    let mut n = 0u64;
    while let Some(d) = text.get(pos).and_then(|c| c.to_digit(10)) {
        n = n * 10 + u64::from(d);
        if n > MAX_NUMBER {
            return None;
        }
        pos += 1;
    }
    Some((pos, n))
}

/// The conversion after the `%` before `start`, and where it ends.
fn conversion(text: &[char], start: usize) -> Option<(FormatPart, usize)> {
    let mut pos = start;
    let ignored = *text.get(pos)? == '_';
    pos += usize::from(ignored);
    let mut flags = Vec::new();
    while let Some(c) = text.get(pos).filter(|c| "0-+# ".contains(**c)) {
        if flags.contains(c) {
            return None;
        }
        flags.push(*c);
        pos += 1;
    }
    let has = |c: char| flags.contains(&c);
    let (plus, space, alternate) = (has('+'), has(' '), has('#'));
    let side = match (has('0'), has('-')) {
        (false, false) => Side::Right,
        (false, true) => Side::Left,
        (true, false) => Side::Zeros,
        (true, true) => return None,
    };
    let padding = match text.get(pos)? {
        '0'..='9' => {
            let (end, width) = number(text, pos)?;
            pos = end;
            Padding::Literal { side, width }
        }
        '*' => {
            pos += 1;
            Padding::Argument { side }
        }
        _ => match side {
            Side::Left => return None,
            // `%0c`, `%0d` and the like.
            Side::Zeros => Padding::Literal {
                side: Side::Right,
                width: 0,
            },
            Side::Right => Padding::None,
        },
    };
    let mut precision = Precision::None;
    if *text.get(pos)? == '.' {
        pos += 1;
        precision = match text.get(pos)? {
            '0'..='9' => {
                let (end, n) = number(text, pos)?;
                pos = end;
                Precision::Literal(n)
            }
            '*' => {
                pos += 1;
                Precision::Argument
            }
            _ => return None,
        };
    }
    let symbol = *text.get(pos)?;
    pos += 1;

    let no_flags = !plus && !space && !alternate;
    let no_precision = precision == Precision::None;
    let plain = no_flags && no_precision && padding == Padding::None;
    let is_int = |c: char| "dixXou".contains(c);
    let conv = |kind| {
        let conversion = Conversion {
            kind,
            padding,
            precision,
            sign: match (plus, space) {
                (true, _) => Sign::Plus,
                (_, true) => Sign::Space,
                _ => Sign::Minus,
            },
            alternate,
        };
        Some(FormatPart::Conv(conversion))
    };
    // The width of a conversion of `Scanf`, or of an ignored one.
    let scan_width = match padding {
        Padding::None => Some(None),
        Padding::Literal {
            side: Side::Right,
            width,
        } => Some(Some(width)),
        _ => None,
    };
    let part = match symbol {
        ',' | '!' if plain && !ignored => FormatPart::Lit(String::new()),
        '%' | '@' if plain && !ignored => lit(symbol),
        'c' if no_flags && no_precision => match scan_width? {
            // `%0c` is for `Scanf`, and `Printf` takes it for `%c`.
            None | Some(0) if !ignored => conv(ConversionKind::Char)?,
            None | Some(0) => unsupported(text, start - 1, pos),
            Some(_) => return None,
        },
        'C' if plain && !ignored => conv(ConversionKind::CamlChar)?,
        'C' | 'r' if plain => unsupported(text, start - 1, pos),
        's' | 'S' | 'b' | 'B' if no_flags && no_precision => {
            let zeros = matches!(
                padding,
                Padding::Literal {
                    side: Side::Zeros,
                    ..
                } | Padding::Argument { side: Side::Zeros }
            );
            if zeros || (ignored && scan_width.is_none()) {
                return None;
            }
            match symbol {
                _ if ignored => unsupported(text, start - 1, pos),
                's' => conv(ConversionKind::Str)?,
                'S' => conv(ConversionKind::CamlStr)?,
                _ => conv(ConversionKind::Bool)?,
            }
        }
        'N' if plain => unsupported(text, start - 1, pos),
        'l' | 'n' | 'L' if !text.get(pos).is_some_and(|c| is_int(*c)) => {
            if !plain {
                return None;
            }
            unsupported(text, start - 1, pos)
        }
        'd' | 'i' | 'x' | 'X' | 'o' | 'u' | 'l' | 'n' | 'L' => {
            let mut base = symbol;
            if !is_int(symbol) {
                base = text[pos];
                pos += 1;
            }
            let decimal = matches!(base, 'd' | 'i');
            if usize::from(plus) + usize::from(space) + usize::from(alternate) > 1
                || ((plus || space) && !decimal)
            {
                return None;
            }
            if ignored {
                if plus || !no_precision || scan_width.is_none() {
                    return None;
                }
                unsupported(text, start - 1, pos)
            } else {
                let zeros = side == Side::Zeros
                    && matches!(
                        padding,
                        Padding::Literal {
                            side: Side::Zeros,
                            ..
                        } | Padding::Argument { .. }
                    );
                if zeros && !no_precision {
                    return None;
                }
                conv(ConversionKind::Int {
                    symbol: if decimal { 'd' } else { base },
                    bits: match symbol {
                        'l' => 32,
                        'n' | 'L' => 64,
                        _ => 63,
                    },
                })?
            }
        }
        'f' | 'e' | 'E' | 'g' | 'G' | 'F' | 'h' | 'H' => {
            if plus && space {
                return None;
            }
            if ignored {
                if plus || scan_width.is_none() || precision == Precision::Argument {
                    return None;
                }
                unsupported(text, start - 1, pos)
            } else {
                conv(ConversionKind::Float { symbol })?
            }
        }
        'a' if plain && !ignored => conv(ConversionKind::Custom)?,
        't' if plain && !ignored => conv(ConversionKind::Continuation)?,
        '{' | '(' | '[' if no_flags && no_precision && scan_width.is_some() => {
            if symbol == '[' {
                pos = char_set_end(text, pos)?;
            } else {
                let end = subformat_end(text, pos, if symbol == '{' { '}' } else { ')' })?;
                let sub: String = text[pos..end].iter().collect();
                parse(&sub, false)?;
                pos = end + 2;
            }
            unsupported(text, start - 1, pos)
        }
        _ => return None,
    };
    Some((part, pos))
}

/// Where the `%)` or the `%}` that ends a sub-format is.
fn subformat_end(text: &[char], mut pos: usize, close: char) -> Option<usize> {
    loop {
        if *text.get(pos)? != '%' {
            pos += 1;
            continue;
        }
        let mut next = pos + 1;
        let mut c = *text.get(next)?;
        if c == close {
            return Some(pos);
        }
        if c == '_' {
            next += 1;
            c = *text.get(next)?;
        } else if c == '}' || c == ')' {
            return None;
        }
        pos = match c {
            '{' => subformat_end(text, next + 1, '}')? + 2,
            '(' => subformat_end(text, next + 1, ')')? + 2,
            _ => next + 1,
        };
    }
}

/// Where the set of characters after `%[` ends.
fn char_set_end(text: &[char], mut pos: usize) -> Option<usize> {
    if *text.get(pos)? == '^' {
        pos += 1;
    }
    // The character before `pos` that no range has used, if there is one.
    let mut last = Some(*text.get(pos)?);
    pos += 1;
    loop {
        let c = *text.get(pos)?;
        pos += 1;
        match (last, c) {
            (_, ']') => return Some(pos),
            (None, '-') => {}
            (None, _) => last = Some(c),
            (Some(_), '-') => {
                match *text.get(pos)? {
                    ']' => return Some(pos + 1),
                    '%' if matches!(text.get(pos + 1)?, '%' | '@') => pos += 2,
                    '%' => return None,
                    _ => pos += 1,
                }
                last = None;
            }
            (Some('%'), '%' | '@') => last = None,
            (Some('%'), _) => return None,
            (Some(_), _) => last = Some(c),
        }
    }
}
