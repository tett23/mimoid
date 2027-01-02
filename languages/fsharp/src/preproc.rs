//! F# conditional compilation preprocessor and compile options (ADR 0486).

use std::collections::BTreeSet;

/// Options specific to the F# frontend (ADR 0486).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FSharpCompileOptions {
    /// Conditional compilation symbols passed via `-d` / `--define` (ADR 0486).
    pub defines: BTreeSet<String>,
}

/// Returns whether `sym` is a valid F# conditional compilation symbol (`[A-Za-z_][A-Za-z0-9_]*`).
#[must_use]
pub fn is_valid_symbol(sym: &str) -> bool {
    let mut chars = sym.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[derive(Clone, Copy, Debug)]
struct IfFrame {
    parent_active: bool,
    cur_active: bool,
    any_taken: bool,
    seen_else: bool,
    open_line: usize,
    open_col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StringKind {
    Normal,
    Verbatim,
    Triple,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LexState {
    comment_depth: usize,
    in_string: Option<StringKind>,
}

#[derive(Clone, Copy, Debug)]
enum DirectiveTag {
    If,
    Elif,
    Else,
    Endif,
}

#[derive(Clone, Copy, Debug)]
struct DirectiveLine<'a> {
    tag: DirectiveTag,
    hash_col: usize,
    rest: &'a str,
    rest_col: usize,
}

/// Evaluate `#if` / `#elif` / `#else` / `#endif` with `COMPILED` plus `defines`, preserving line numbers.
pub fn preprocess_source(source: &str, defines: &BTreeSet<String>) -> Result<String, String> {
    let mut out = String::with_capacity(source.len());
    let mut stack: Vec<IfFrame> = Vec::new();
    let mut lex_state = LexState::default();

    for (idx, (line, ending)) in split_lines_with_endings(source).enumerate() {
        let line_no = idx + 1;
        let active = stack.last().is_none_or(|f| f.cur_active);
        let can_check_directive =
            !active || (lex_state.comment_depth == 0 && lex_state.in_string.is_none());

        if can_check_directive && let Some(dir) = parse_directive_line(line, idx == 0) {
            let hash_col = dir.hash_col;
            let rest = dir.rest;
            let rest_col = dir.rest_col;
            match dir.tag {
                DirectiveTag::If => {
                    let cond = if active {
                        eval_cond(rest, line_no, rest_col, defines)?
                    } else {
                        false
                    };
                    stack.push(IfFrame {
                        parent_active: active,
                        cur_active: active && cond,
                        any_taken: active && cond,
                        seen_else: false,
                        open_line: line_no,
                        open_col: hash_col,
                    });
                }
                DirectiveTag::Elif => {
                    let Some(top) = stack.last_mut() else {
                        return Err(format!(
                            "{line_no}:{hash_col}: unexpected `#elif` without matching `#if`"
                        ));
                    };
                    if top.seen_else {
                        return Err(format!(
                            "{line_no}:{hash_col}: `#elif` cannot appear after `#else`"
                        ));
                    }
                    if top.parent_active {
                        let cond = eval_cond(rest, line_no, rest_col, defines)?;
                        if !top.any_taken && cond {
                            top.cur_active = true;
                            top.any_taken = true;
                        } else {
                            top.cur_active = false;
                        }
                    } else {
                        top.cur_active = false;
                    }
                }
                DirectiveTag::Else => {
                    check_directive_tail(rest, line_no, rest_col, "#else")?;
                    let Some(top) = stack.last_mut() else {
                        return Err(format!(
                            "{line_no}:{hash_col}: unexpected `#else` without matching `#if`"
                        ));
                    };
                    if top.seen_else {
                        return Err(format!(
                            "{line_no}:{hash_col}: duplicate `#else` in `#if` block"
                        ));
                    }
                    top.seen_else = true;
                    top.cur_active = top.parent_active && !top.any_taken;
                    if top.cur_active {
                        top.any_taken = true;
                    }
                }
                DirectiveTag::Endif => {
                    check_directive_tail(rest, line_no, rest_col, "#endif")?;
                    if stack.pop().is_none() {
                        return Err(format!(
                            "{line_no}:{hash_col}: unexpected `#endif` without matching `#if`"
                        ));
                    }
                }
            }
            if stack.last().is_none_or(|f| f.cur_active) {
                lex_state = LexState::default();
            }
            out.push_str(ending);
            continue;
        }

        if active {
            scan_active_line(&mut lex_state, line);
            out.push_str(line);
        }
        out.push_str(ending);
    }

    if let Some(unclosed) = stack.last() {
        return Err(format!(
            "{}:{}: unclosed `#if` directive",
            unclosed.open_line, unclosed.open_col
        ));
    }

    Ok(out)
}

fn split_lines_with_endings(source: &str) -> impl Iterator<Item = (&str, &str)> {
    let bytes = source.as_bytes();
    let mut pos = 0;
    std::iter::from_fn(move || {
        if pos >= bytes.len() {
            return None;
        }
        let start = pos;
        while pos < bytes.len() && bytes[pos] != b'\n' {
            pos += 1;
        }
        if pos < bytes.len() && bytes[pos] == b'\n' {
            let line_end = if pos > start && bytes[pos - 1] == b'\r' {
                pos - 1
            } else {
                pos
            };
            let line = &source[start..line_end];
            let ending = &source[line_end..=pos];
            pos += 1;
            Some((line, ending))
        } else {
            Some((&source[start..], ""))
        }
    })
}

fn is_ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn parse_directive_line(line: &str, is_first_line: bool) -> Option<DirectiveLine<'_>> {
    let mut char_idx = 0usize;
    let mut byte_idx = 0usize;

    if is_first_line && line.starts_with('\u{FEFF}') {
        byte_idx += '\u{FEFF}'.len_utf8();
        char_idx += 1;
    }

    for ch in line[byte_idx..].chars() {
        if ch == ' ' || ch == '\t' {
            byte_idx += ch.len_utf8();
            char_idx += 1;
        } else {
            break;
        }
    }

    let rest = &line[byte_idx..];
    if !rest.starts_with('#') {
        return None;
    }
    let hash_col = char_idx + 1;
    let after_hash = &rest[1..];

    for (kw, tag) in [
        ("endif", DirectiveTag::Endif),
        ("elif", DirectiveTag::Elif),
        ("else", DirectiveTag::Else),
        ("if", DirectiveTag::If),
    ] {
        if let Some(tail) = after_hash.strip_prefix(kw)
            && tail.chars().next().is_none_or(|c| !is_ident_continue(c))
        {
            let rest_col = hash_col + 1 + kw.len();
            return Some(DirectiveLine {
                tag,
                hash_col,
                rest: tail,
                rest_col,
            });
        }
    }

    None
}

fn check_directive_tail(
    rest: &str,
    line_no: usize,
    base_col: usize,
    name: &str,
) -> Result<(), String> {
    let mut col = base_col;
    for (idx, ch) in rest.char_indices() {
        if ch == ' ' || ch == '\t' {
            col += 1;
            continue;
        }
        if rest[idx..].starts_with("//") {
            return Ok(());
        }
        return Err(format!(
            "{line_no}:{col}: unexpected trailing token after `{name}`"
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok<'a> {
    Ident(&'a str),
    Not,
    And,
    Or,
    LParen,
    RParen,
}

#[derive(Clone, Debug)]
struct SpannedTok<'a> {
    tok: Tok<'a>,
    col: usize,
}

fn tokenize_cond(
    rest: &str,
    line_no: usize,
    base_col: usize,
) -> Result<(Vec<SpannedTok<'_>>, usize), String> {
    let mut tokens = Vec::new();
    let bytes = rest.as_bytes();
    let mut i = 0;
    let mut col = base_col;

    while i < bytes.len() {
        let ch = rest[i..].chars().next().unwrap();
        if ch == ' ' || ch == '\t' {
            i += 1;
            col += 1;
            continue;
        }
        if bytes[i..].starts_with(b"//") {
            break;
        }
        if bytes[i..].starts_with(b"||") {
            tokens.push(SpannedTok { tok: Tok::Or, col });
            i += 2;
            col += 2;
            continue;
        }
        if bytes[i..].starts_with(b"&&") {
            tokens.push(SpannedTok { tok: Tok::And, col });
            i += 2;
            col += 2;
            continue;
        }
        match ch {
            '!' => {
                tokens.push(SpannedTok { tok: Tok::Not, col });
                i += 1;
                col += 1;
            }
            '(' => {
                tokens.push(SpannedTok {
                    tok: Tok::LParen,
                    col,
                });
                i += 1;
                col += 1;
            }
            ')' => {
                tokens.push(SpannedTok {
                    tok: Tok::RParen,
                    col,
                });
                i += 1;
                col += 1;
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                let start_col = col;
                i += 1;
                col += 1;
                while i < bytes.len() {
                    let next = bytes[i] as char;
                    if next.is_ascii_alphanumeric() || next == '_' {
                        i += 1;
                        col += 1;
                    } else {
                        break;
                    }
                }
                tokens.push(SpannedTok {
                    tok: Tok::Ident(&rest[start..i]),
                    col: start_col,
                });
            }
            other => {
                return Err(format!(
                    "{line_no}:{col}: unexpected character `{other}` in preprocessor condition"
                ));
            }
        }
    }

    Ok((tokens, col))
}

struct ExprParser<'a> {
    tokens: Vec<SpannedTok<'a>>,
    pos: usize,
    line_no: usize,
    end_col: usize,
    defines: &'a BTreeSet<String>,
}

impl<'a> ExprParser<'a> {
    fn peek(&self) -> Option<&SpannedTok<'a>> {
        self.tokens.get(self.pos)
    }

    fn err_here(&self, msg: &str) -> String {
        let col = self.peek().map_or(self.end_col, |t| t.col);
        format!("{}:{col}: {msg}", self.line_no)
    }

    fn parse_or(&mut self) -> Result<bool, String> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek().map(|t| &t.tok), Some(Tok::Or)) {
            self.pos += 1;
            let rhs = self.parse_and()?;
            lhs = lhs || rhs;
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<bool, String> {
        let mut lhs = self.parse_not()?;
        while matches!(self.peek().map(|t| &t.tok), Some(Tok::And)) {
            self.pos += 1;
            let rhs = self.parse_not()?;
            lhs = lhs && rhs;
        }
        Ok(lhs)
    }

    fn parse_not(&mut self) -> Result<bool, String> {
        if matches!(self.peek().map(|t| &t.tok), Some(Tok::Not)) {
            self.pos += 1;
            return Ok(!self.parse_not()?);
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<bool, String> {
        let Some(tok) = self.peek().cloned() else {
            return Err(self.err_here("expected symbol or `(` in preprocessor condition"));
        };
        match tok.tok {
            Tok::Ident(name) => {
                self.pos += 1;
                Ok(name == "COMPILED" || self.defines.contains(name))
            }
            Tok::LParen => {
                self.pos += 1;
                let inner = self.parse_or()?;
                match self.peek() {
                    Some(SpannedTok {
                        tok: Tok::RParen, ..
                    }) => {
                        self.pos += 1;
                        Ok(inner)
                    }
                    _ => Err(self.err_here("expected `)` in preprocessor condition")),
                }
            }
            _ => Err(format!(
                "{}:{}: unexpected token in preprocessor condition",
                self.line_no, tok.col
            )),
        }
    }
}

fn eval_cond(
    rest: &str,
    line_no: usize,
    base_col: usize,
    defines: &BTreeSet<String>,
) -> Result<bool, String> {
    let (tokens, end_col) = tokenize_cond(rest, line_no, base_col)?;
    if tokens.is_empty() {
        return Err(format!(
            "{line_no}:{end_col}: expected preprocessor condition expression"
        ));
    }
    let mut parser = ExprParser {
        tokens,
        pos: 0,
        line_no,
        end_col,
        defines,
    };
    let val = parser.parse_or()?;
    if let Some(extra) = parser.peek() {
        return Err(format!(
            "{line_no}:{}: unexpected trailing token in preprocessor condition",
            extra.col
        ));
    }
    Ok(val)
}

fn scan_active_line(state: &mut LexState, line: &str) {
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        match state.in_string {
            Some(StringKind::Normal) => {
                if bytes[i] == b'\\' {
                    i += 1;
                    if let Some(ch) = line[i..].chars().next() {
                        i += ch.len_utf8();
                    }
                } else if bytes[i] == b'"' {
                    state.in_string = None;
                    i += 1;
                } else {
                    i += line[i..].chars().next().unwrap().len_utf8();
                }
            }
            Some(StringKind::Verbatim) => {
                if bytes[i] == b'"' {
                    if bytes.get(i + 1) == Some(&b'"') {
                        i += 2;
                    } else {
                        state.in_string = None;
                        i += 1;
                    }
                } else {
                    i += line[i..].chars().next().unwrap().len_utf8();
                }
            }
            Some(StringKind::Triple) => {
                if bytes[i..].starts_with(b"\"\"\"") {
                    state.in_string = None;
                    i += 3;
                } else {
                    i += line[i..].chars().next().unwrap().len_utf8();
                }
            }
            None if state.comment_depth > 0 => {
                if bytes[i..].starts_with(b"*)") {
                    state.comment_depth -= 1;
                    i += 2;
                } else if bytes[i..].starts_with(b"(*") && bytes.get(i + 2) != Some(&b')') {
                    state.comment_depth += 1;
                    i += 2;
                } else if bytes[i..].starts_with(b"\"\"\"") {
                    state.in_string = Some(StringKind::Triple);
                    i += 3;
                } else if bytes[i..].starts_with(b"@$\"") {
                    state.in_string = Some(StringKind::Verbatim);
                    i += 3;
                } else if bytes[i..].starts_with(b"@\"") {
                    state.in_string = Some(StringKind::Verbatim);
                    i += 2;
                } else if bytes[i] == b'"' {
                    state.in_string = Some(StringKind::Normal);
                    i += 1;
                } else if bytes[i] == b'\''
                    && let Some(len) = char_lit_len(&line[i..])
                {
                    i += len;
                } else {
                    i += line[i..].chars().next().unwrap().len_utf8();
                }
            }
            None => {
                if bytes[i..].starts_with(b"//") {
                    break;
                } else if bytes[i..].starts_with(b"(*") && bytes.get(i + 2) != Some(&b')') {
                    state.comment_depth = 1;
                    i += 2;
                } else if bytes[i..].starts_with(b"\"\"\"") {
                    state.in_string = Some(StringKind::Triple);
                    i += 3;
                } else if bytes[i..].starts_with(b"@$\"") {
                    state.in_string = Some(StringKind::Verbatim);
                    i += 3;
                } else if bytes[i..].starts_with(b"@\"") {
                    state.in_string = Some(StringKind::Verbatim);
                    i += 2;
                } else if bytes[i] == b'"' {
                    state.in_string = Some(StringKind::Normal);
                    i += 1;
                } else if bytes[i] == b'\''
                    && let Some(len) = char_lit_len(&line[i..])
                {
                    i += len;
                } else {
                    i += line[i..].chars().next().unwrap().len_utf8();
                }
            }
        }
    }
}

fn char_lit_len(s: &str) -> Option<usize> {
    let rest = s.strip_prefix('\'')?;
    if let Some(esc) = rest.strip_prefix('\\') {
        let b = esc.as_bytes();
        if b.len() >= 4 && b[..3].iter().all(u8::is_ascii_digit) && b[3] == b'\'' {
            return Some(1 + 1 + 4);
        }
        if b.len() >= 6
            && b[0] == b'u'
            && b[1..5].iter().all(u8::is_ascii_hexdigit)
            && b[5] == b'\''
        {
            return Some(1 + 1 + 6);
        }
        if b.len() >= 10
            && b[0] == b'U'
            && b[1..9].iter().all(u8::is_ascii_hexdigit)
            && b[9] == b'\''
        {
            return Some(1 + 1 + 10);
        }
        if b.len() >= 4
            && b[0] == b'x'
            && b[1..3].iter().all(u8::is_ascii_hexdigit)
            && b[3] == b'\''
        {
            return Some(1 + 1 + 4);
        }
        let ch = esc.chars().next()?;
        if ch == '\n' || ch == '\r' {
            return None;
        }
        let after = &esc[ch.len_utf8()..];
        if after.starts_with('\'') {
            return Some(1 + 1 + ch.len_utf8() + 1);
        }
        None
    } else {
        let ch = rest.chars().next()?;
        if ch == '\'' || ch == '\\' || ch == '\n' || ch == '\r' {
            return None;
        }
        let after = &rest[ch.len_utf8()..];
        if after.starts_with('\'') {
            return Some(1 + ch.len_utf8() + 1);
        }
        None
    }
}
