//! Names in Lean text.

/// The parts of a Lean name such as `Spec.Solve` or `A.«b c»`.
pub(crate) fn parse(name: &str) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut rest = name;
    loop {
        let (part, after) = match rest.strip_prefix('«') {
            Some(quoted) => quoted.split_once('»')?,
            None => rest.split_at(rest.find('.').unwrap_or(rest.len())),
        };
        component(part)?;
        parts.push(part.to_owned());
        if after.is_empty() {
            return Some(parts);
        }
        rest = after.strip_prefix('.')?;
    }
}

/// `name` as one component of a Lean name, in `«»` unless it is a plain identifier. `None` when
/// Lean has no such name.
pub(crate) fn component(name: &str) -> Option<String> {
    if name.is_empty() || name.chars().any(|c| c.is_control() || "«»".contains(c)) {
        return None;
    }
    let plain = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'');
    Some(if plain {
        name.to_owned()
    } else {
        format!("«{name}»")
    })
}

/// `parts` as one absolute name.
pub(crate) fn absolute(parts: &[String]) -> Option<String> {
    let parts: Vec<String> = parts.iter().map(|p| component(p)).collect::<Option<_>>()?;
    Some(format!("_root_.{}", parts.join(".")))
}

/// The name that `Prog` gives to the function `func`. `None` when Lean has no such name, or when
/// `Prog` uses it for something else.
pub(crate) fn of_func(func: &str) -> Option<String> {
    let taken = func == "program"
        || func
            .strip_prefix('f')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    // No keyword of Lean has two underscores, and most linked names do.
    component(func)
        .filter(|_| !taken)
        .map(|c| match c.starts_with('«') || c.contains("__") {
            true => c,
            false => format!("«{c}»"),
        })
}

/// `text` as a string literal of Lean.
pub(crate) fn string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c if c.is_ascii_control() => out.push_str(&format!("\\x{:02x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0471_i1_names_are_quoted() {
        assert_eq!(parse("Spec.Solve").unwrap(), ["Spec", "Solve"]);
        assert_eq!(parse("A.«b.c».d").unwrap(), ["A", "b.c", "d"]);
        for bad in ["", ".", "A.", ".A", "A..B", "«a", "«a»b", "a«b»", "A.«»"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        let words = parse("Spec.True := trivial --").unwrap();
        assert_eq!(
            absolute(&words).unwrap(),
            "_root_.Spec.«True := trivial --»"
        );
        assert_eq!(of_func("Main__solve").unwrap(), "Main__solve");
        assert_eq!(of_func("end").unwrap(), "«end»");
        assert_eq!(of_func("go.1").unwrap(), "«go.1»");
        for bad in ["f0", "f12", "program", "a»b", "a\nb", ""] {
            assert_eq!(of_func(bad), None, "{bad}");
        }
        assert_eq!(of_func("f").unwrap(), "«f»");
        assert_eq!(string("a\"\\\n\u{1}é"), "\"a\\\"\\\\\\n\\x01é\"");
    }
}
