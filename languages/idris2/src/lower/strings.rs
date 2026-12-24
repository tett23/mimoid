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
