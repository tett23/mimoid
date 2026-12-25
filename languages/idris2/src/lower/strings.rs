//! The parts of a string literal: `"..."`, a raw `#"..."#`, and a `"""` on several lines, each
//! with `\{...}` for the values that it holds.

use mimoid_lang_common::escape;
use mimoid_lang_common::peghs::CstNode;

pub(super) enum StrPart<'a> {
    Text(String),
    /// The node of `\{...}`, and its expression.
    Value(&'a CstNode, &'a CstNode),
}

/// The parts of the literal `sl` in order. No text is empty.
pub(super) fn str_lit_parts(sl: &CstNode) -> Result<Vec<StrPart<'_>>, String> {
    let at = |e: &str| escape::at(sl, e);
    let mut texts = vec![String::new()];
    let mut values = Vec::new();
    split(sl, &mut texts, &mut values);
    let whole = sl.collect_text();
    let hashes = whole.chars().take_while(|c| *c == '#').count();
    let multi = is_multi_line(sl);
    let quotes = if multi { 3 } else { 1 };
    let last = texts.len() - 1;
    let end = texts[last].trim_end().len().saturating_sub(hashes + quotes);
    texts[last].truncate(end);
    let open = (hashes + quotes).min(texts[0].len());
    texts[0].drain(..open);
    if multi {
        trim_lines(&mut texts).map_err(at)?;
    } else if texts.iter().any(|t| t.contains('\n')) {
        return Err(at("a string on several lines starts with `\"\"\"`"));
    }
    let mut parts = Vec::new();
    let mut values = values.into_iter();
    for text in texts {
        let text = escape::text(escape::idris(&text, hashes)).map_err(|e| at(&e))?;
        if !text.is_empty() {
            parts.push(StrPart::Text(text));
        }
        parts.extend(values.next().map(|(at, e)| StrPart::Value(at, e)));
    }
    Ok(parts)
}

/// Whether the literal starts with `"""`.
pub(super) fn is_multi_line(sl: &CstNode) -> bool {
    let text = sl.collect_text();
    text.trim_start_matches('#').starts_with("\"\"\"")
}

/// The text of a literal in a pattern or in a macro, which holds no values. Like Idris 2, a text
/// on several lines is not a pattern.
pub(super) fn extract_str_lit(sl: &CstNode) -> Result<String, String> {
    let mut parts = str_lit_parts(sl)?;
    match (parts.pop(), parts.is_empty()) {
        (None, _) => Ok(String::new()),
        (Some(StrPart::Text(s)), true) if !is_multi_line(sl) => Ok(s),
        _ => Err(escape::at(sl, "unsupported string")),
    }
}

/// Split the source text of a literal at its values.
fn split<'a>(
    n: &'a CstNode,
    texts: &mut Vec<String>,
    values: &mut Vec<(&'a CstNode, &'a CstNode)>,
) {
    if n.kind == "Interp"
        && let Some(e) = n.child_rule("Expr")
    {
        values.push((n, e));
        texts.push(String::new());
    } else if n.children.is_empty() {
        if let Some(text) = texts.last_mut() {
            text.push_str(&n.collect_text());
        }
    } else {
        for c in &n.children {
            split(c, texts, values);
        }
    }
}

/// Remove from the lines of a `"""` the first line end, the last one, and as many characters as
/// there are before the closing quotes. There is a value between one text and the next.
fn trim_lines(texts: &mut [String]) -> Result<(), &'static str> {
    const INDENT: &str = "a line has less indentation than the closing quotes";
    let last = texts.len() - 1;
    let start = texts[last].rfind('\n').map(|i| i + 1);
    let closing = &texts[last][start.unwrap_or(0)..];
    if !closing.chars().all(char::is_whitespace) || (start.is_none() && last > 0) {
        return Err("the closing quotes of a string on several lines are on their own line");
    }
    let indent = closing.chars().count();
    let first = texts[0].find('\n').map(|i| i + 1);
    let first = first.filter(|i| texts[0][..*i].trim().is_empty());
    let first = first.ok_or("the text of `\"\"\"` starts on the next line")?;
    texts[last].truncate(start.unwrap_or(0));
    texts[0].drain(..first);

    let mut line_start = true;
    for (i, text) in texts.iter_mut().enumerate() {
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            if !line_start {
                out.push_str(line);
                line_start = line.ends_with('\n');
                continue;
            }
            line_start = line.ends_with('\n');
            let before: String = line.chars().take(indent).collect();
            let short = before.chars().count() < indent && !line_start;
            if short || !before.chars().all(char::is_whitespace) {
                return Err(INDENT);
            }
            let rest = &line[before.len()..];
            // The indentation reaches over the end of a blank line.
            out.push_str(if rest.is_empty() && line_start {
                "\n"
            } else {
                rest
            });
        }
        if i < last {
            if line_start && indent > 0 {
                return Err(INDENT);
            }
            line_start = false;
        }
        *text = out;
    }
    for end in ['\n', '\r'] {
        if texts[last].ends_with(end) {
            texts[last].pop();
        }
    }
    Ok(())
}

/// The place and the message for the first string that its line leaves open, if there is one. The
/// grammar has no tree for such a source, and the parser reports the start of the file.
pub(super) fn unclosed_string(source: &str) -> Option<String> {
    let src: Vec<char> = source.chars().collect();
    let Err(Some((at, message))) = skip_code(&src, 0, 0) else {
        return None;
    };
    let line = 1 + src[..at].iter().filter(|c| **c == '\n').count();
    let column = 1 + src[..at].iter().rev().take_while(|c| **c != '\n').count();
    Some(format!("{line}:{column}: {message}"))
}

/// The end of what was skipped, or the string that is left open. `Err(None)` gives up.
type Skipped = Result<usize, Option<(usize, &'static str)>>;

/// Skip tokens from `i` to the end, or below a string (`depth > 0`) to after the closing `}`.
fn skip_code(src: &[char], mut i: usize, depth: usize) -> Skipped {
    const MAX_DEPTH: usize = 64;
    if depth > MAX_DEPTH {
        return Err(None);
    }
    let starts = |i: usize, text: &str| {
        text.chars()
            .enumerate()
            .all(|(k, c)| src.get(i + k) == Some(&c))
    };
    let mut braces = 0usize;
    while let Some(&c) = src.get(i) {
        let hashes = src[i..].iter().take_while(|c| **c == '#').count();
        if src.get(i + hashes) == Some(&'"') {
            i = skip_string(src, i, hashes, depth)?;
        } else if starts(i, "{-") {
            i = skip_block_comment(src, i);
        } else if starts(i, "--") || starts(i, "|||") {
            i += src[i..].iter().take_while(|c| **c != '\n').count();
        } else if c.is_alphanumeric() || c == '_' {
            let word = |c: &&char| c.is_alphanumeric() || matches!(c, '_' | '\'');
            i += src[i..].iter().take_while(word).count();
        } else if c == '\'' {
            // `'c'`, `'\n'`, `'\''` or `'\x41'`; any other `'` stands alone.
            let from = if src.get(i + 1) == Some(&'\\') { 3 } else { 2 };
            let close = src.iter().skip(i + from).take(8).position(|c| *c == '\'');
            i += match close {
                Some(0) => from + 1,
                Some(k) if from == 3 => from + k + 1,
                _ => 1,
            };
        } else if ":!#$%&*+./<=>?@\\^|-~".contains(c) {
            let operator = |c: &&char| ":!#$%&*+./<=>?@\\^|-~".contains(**c);
            i += src[i..].iter().take_while(operator).count();
        } else {
            match c {
                '{' => braces += 1,
                '}' if braces == 0 && depth > 0 => return Ok(i + 1),
                '}' => braces = braces.saturating_sub(1),
                _ => {}
            }
            i += 1;
        }
    }
    if depth > 0 { Err(None) } else { Ok(i) }
}

/// Skip the string at `start`, whose quotes come after `hashes` characters.
fn skip_string(src: &[char], start: usize, hashes: usize, depth: usize) -> Skipped {
    let count = |i: usize, c: char| src.iter().skip(i).take_while(|x| **x == c).count();
    let open = start + hashes;
    let three = count(open, '"') >= 3;
    let after = src.iter().skip(open + 3);
    let multi = three
        && after
            .take_while(|c| **c != '\n')
            .all(|c| matches!(c, ' ' | '\t' | '\r'));
    let quotes = if multi { 3 } else { 1 };
    let mut i = open + quotes;
    while let Some(&c) = src.get(i) {
        if count(i, '"') >= quotes && count(i + quotes, '#') >= hashes {
            let end = i + quotes + hashes;
            // `"""a` is `""` and then a string that starts with `a`.
            if three && !multi && hashes == 0 && i == open + 1 {
                return skip_string(src, end, 0, depth).map_err(|e| {
                    e.map(|(at, message)| {
                        if at == end {
                            (start, "the text of `\"\"\"` starts on the next line")
                        } else {
                            (at, message)
                        }
                    })
                });
            }
            return Ok(end);
        }
        if c == '\\' && count(i + 1, '#') >= hashes {
            i += 1 + hashes;
            i = if src.get(i) == Some(&'{') {
                skip_code(src, i + 1, depth + 1)?
            } else {
                i + 1
            };
        } else if c == '\n' && !multi {
            break;
        } else {
            i += 1;
        }
    }
    Err(Some((
        start,
        if multi {
            "the string has no closing quotes"
        } else {
            "the string has no closing quote on its line"
        },
    )))
}

/// Skip the block comment at `start`. A `-}` in a string or after `--` does not close it.
fn skip_block_comment(src: &[char], start: usize) -> usize {
    let mut depth = 0usize;
    let mut i = start;
    while let Some(&c) = src.get(i) {
        let dashes = src[i..].iter().take_while(|c| **c == '-').count();
        if dashes > 0 && src.get(i + dashes) == Some(&'}') {
            i += dashes + 1;
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if dashes > 1 {
            i += src[i..].iter().take_while(|c| **c != '\n').count();
        } else if c == '{' && src.get(i + 1) == Some(&'-') {
            depth += 1;
            i += 2;
        } else if c == '"' {
            i = after_quote(src, i + 1).unwrap_or(i + 1);
        } else {
            i += 1;
        }
    }
    i
}

/// The place after the next `"` that no `\` escapes.
fn after_quote(src: &[char], mut i: usize) -> Option<usize> {
    loop {
        match src.get(i)? {
            '"' => return Some(i + 1),
            '\\' => i += 2,
            _ => i += 1,
        }
    }
}
