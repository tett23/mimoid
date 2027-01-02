//! The configuration of a TLA+ specification, which says what TLC checks and for which constants.
//!
//! TLC reads what this module writes and not the file of the user, so that both read the same
//! thing. Whatever makes TLC look at fewer states, without a constant that shows it, is an error.

use std::iter::Peekable;
use std::vec::IntoIter;

/// All words that start a section for TLC 2.19.
const KEYWORDS: [&str; 18] = [
    "ACTION_CONSTRAINT",
    "ACTION_CONSTRAINTS",
    "CHECK_DEADLOCK",
    "CONSTANT",
    "CONSTANTS",
    "CONSTRAINT",
    "CONSTRAINTS",
    "INIT",
    "INVARIANT",
    "INVARIANTS",
    "NEXT",
    "PROPERTIES",
    "PROPERTY",
    "SPECIFICATION",
    "SYMMETRY",
    "TYPE",
    "TYPE_CONSTRAINT",
    "VIEW",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Config {
    /// Each as `<name> = <value>`, in the order of the file.
    constants: Vec<String>,
    /// The lines that name the initial states and the steps.
    behavior: Vec<String>,
    /// The lines that name what has to hold.
    properties: Vec<String>,
}

impl Config {
    /// Reads the text of a configuration. An error starts with the number of its line.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut tokens = Tokens(tokens(text)?.into_iter().peekable());
        let mut out = Self {
            constants: Vec::new(),
            behavior: Vec::new(),
            properties: Vec::new(),
        };
        let mut single: Vec<&str> = Vec::new();
        while let Some((line, word)) = tokens.0.next() {
            let fail = |what: &str| Err(format!("{line}: {what}"));
            if matches!(word, "SPECIFICATION" | "INIT" | "NEXT" | "CHECK_DEADLOCK") {
                if single.contains(&word) {
                    return fail(&format!("a second {word}"));
                }
                single.push(word);
            }
            match word {
                "CONSTANT" | "CONSTANTS" => {
                    while tokens.has_name() {
                        out.constants.push(tokens.constant(line)?);
                    }
                }
                "SPECIFICATION" | "INIT" | "NEXT" => {
                    out.behavior.push(format!("{word} {}", tokens.name(line)?));
                }
                "INVARIANT" | "INVARIANTS" | "PROPERTY" | "PROPERTIES" => {
                    while tokens.has_name() {
                        let name = tokens.name(line)?;
                        out.properties.push(format!("{word} {name}"));
                    }
                }
                "CHECK_DEADLOCK" => match tokens.0.next() {
                    Some((_, "TRUE")) => {}
                    Some((_, "FALSE")) => {
                        return fail(
                            "without CHECK_DEADLOCK, TLC accepts a run that is stuck: make the \
                             normal end a step of the specification instead",
                        );
                    }
                    _ => return fail("expected TRUE or FALSE after CHECK_DEADLOCK"),
                },
                _ if KEYWORDS.contains(&word) => {
                    return fail(&format!(
                        "{word} can leave out states, and the report would not show it: bound the \
                         specification with a constant instead"
                    ));
                }
                _ => {
                    return fail(&format!(
                        "expected a section such as CONSTANT, got '{word}'"
                    ));
                }
            }
        }
        let has = |word| single.contains(&word);
        match (has("SPECIFICATION"), has("INIT"), has("NEXT")) {
            (true, false, false) | (false, true, true) => Ok(out),
            _ => Err("1: expected either SPECIFICATION or both INIT and NEXT".to_owned()),
        }
    }

    /// The constants with their values, as the report shows them.
    pub(crate) fn constants(&self) -> String {
        self.constants.join(", ")
    }

    /// What TLC reads to check the specification.
    pub(crate) fn check(&self) -> String {
        let properties: Vec<&str> = self.properties.iter().map(String::as_str).collect();
        self.with(&properties)
    }

    /// What TLC reads for the same constants and steps, with `lines` instead of the properties.
    pub(crate) fn with(&self, lines: &[&str]) -> String {
        let constants = self.constants.iter().map(|c| format!("CONSTANT {c}\n"));
        let behavior = self.behavior.iter().map(String::as_str);
        let rest = behavior.chain(lines.iter().copied());
        constants.chain(rest.map(|l| format!("{l}\n"))).collect()
    }
}

/// What is left of the file: each token with its line.
struct Tokens<'a>(Peekable<IntoIter<(usize, &'a str)>>);

impl<'a> Tokens<'a> {
    /// Whether a name comes next, and not the next section.
    fn has_name(&mut self) -> bool {
        self.0.peek().is_some_and(|(_, t)| is_name(t))
    }

    /// The name that comes after something in `line`.
    fn name(&mut self, line: usize) -> Result<&'a str, String> {
        match self.0.next() {
            Some((_, name)) if is_name(name) => Ok(name),
            Some((line, other)) => Err(format!("{line}: expected a name, got '{other}'")),
            None => Err(format!("{line}: a name is missing")),
        }
    }

    fn constant(&mut self, line: usize) -> Result<String, String> {
        let name = self.name(line)?;
        match self.0.next() {
            Some((line, "=")) => Ok(format!("{name} = {}", self.value(line)?)),
            Some((line, "<-")) => Err(format!(
                "{line}: '{name} <- ..' hides the value of {name} from the report: write the \
                 value with '=' instead"
            )),
            other => {
                let line = other.map_or(line, |t| t.0);
                Err(format!("{line}: expected '{name} = <value>'"))
            }
        }
    }

    fn value(&mut self, line: usize) -> Result<String, String> {
        let (line, token) = (self.0.next()).ok_or(format!("{line}: a value is missing"))?;
        if token != "{" {
            let atom = is_name(token) || is_number(token) || token.starts_with('"');
            return match atom || token == "TRUE" || token == "FALSE" {
                true => Ok(token.to_owned()),
                false => Err(format!("{line}: cannot read the value at '{token}'")),
            };
        }
        if self.0.next_if(|(_, t)| *t == "}").is_some() {
            return Ok("{}".to_owned());
        }
        let mut items = Vec::new();
        loop {
            items.push(self.value(line)?);
            match self.0.next() {
                Some((_, ",")) => {}
                Some((_, "}")) => return Ok(format!("{{{}}}", items.join(", "))),
                Some((line, other)) => {
                    return Err(format!("{line}: expected ',' or '}}', got '{other}'"));
                }
                None => return Err(format!("{line}: '}}' is missing")),
            }
        }
    }
}

/// Whether `word` is a number that TLC can hold.
pub(crate) fn is_number(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit()) && word.parse::<i32>().is_ok()
}

fn is_name(word: &str) -> bool {
    !KEYWORDS.contains(&word)
        && !matches!(word, "TRUE" | "FALSE")
        && word.bytes().any(|b| b.is_ascii_alphabetic())
        && word.bytes().all(is_word_byte)
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'!'
}

/// The tokens of `text` with their lines, without the comments.
fn tokens(text: &str) -> Result<Vec<(usize, &str)>, String> {
    let mut out = Vec::new();
    let (mut rest, mut line) = (text, 1);
    while let Some(c) = rest.chars().next() {
        let fail = |what: &str| Err(format!("{line}: {what}"));
        let (len, is_token) = match c {
            _ if c.is_ascii_whitespace() => (1, false),
            '\\' if rest.starts_with("\\*") => (rest.find('\n').unwrap_or(rest.len()), false),
            '(' if rest.starts_with("(*") => match comment(rest) {
                Some(len) => (len, false),
                None => return fail("a comment without an end"),
            },
            '"' => {
                let plain = |b: u8| (b == b' ' || b.is_ascii_graphic()) && b != b'\\';
                match rest[1..].split_once('"') {
                    Some((s, _)) if s.bytes().all(plain) => (s.len() + 2, true),
                    _ => return fail("cannot read this string"),
                }
            }
            '<' if rest.starts_with("<-") => (2, true),
            '{' | '}' | ',' | '=' => (1, true),
            _ => match rest.bytes().take_while(|b| is_word_byte(*b)).count() {
                0 => return fail(&format!("cannot read '{c}'")),
                len => (len, true),
            },
        };
        if is_token {
            out.push((line, &rest[..len]));
        }
        line += rest[..len].matches('\n').count();
        rest = &rest[len..];
    }
    Ok(out)
}

/// The length of the comment at the start of `text`. Comments nest.
fn comment(text: &str) -> Option<usize> {
    let (mut depth, mut at) = (0usize, 0);
    while at < text.len() {
        at += match text.as_bytes()[at..] {
            [b'(', b'*', ..] => {
                depth += 1;
                2
            }
            [b'*', b')', ..] => {
                depth -= 1;
                2
            }
            _ => 1,
        };
        if depth == 0 {
            return Some(at);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0471_i10_constants_are_read_for_the_report() {
        for (text, want) in [
            ("CONSTANT T = {1, 2}\nSPECIFICATION Spec", "T = {1, 2}"),
            (
                "SPECIFICATION Spec CONSTANTS\n  A = {a,b} \\* B = 1\n  N = 3 (* (* *) M = 2 *)\n\
                 S = {{}, {\"x y\"}} CONSTANT F = TRUE INVARIANT I",
                "A = {a, b}, N = 3, S = {{}, {\"x y\"}}, F = TRUE",
            ),
            ("INIT I NEXT N", ""),
        ] {
            assert_eq!(Config::parse(text).unwrap().constants(), want, "{text}");
        }
    }

    #[test]
    fn adr0471_i10_tlc_reads_what_was_understood() {
        let text = "CONSTANT\r\n  T = {1,\n  2} M = m\nINVARIANTS A B \\* CONSTRAINT C\n\
                    PROPERTY P\nCHECK_DEADLOCK TRUE\nINIT I\nNEXT Mod!N";
        let config = Config::parse(text).unwrap();
        assert_eq!(
            config.check(),
            "CONSTANT T = {1, 2}\nCONSTANT M = m\nINIT I\nNEXT Mod!N\nINVARIANTS A\n\
             INVARIANTS B\nPROPERTY P\n"
        );
        assert_eq!(
            config.with(&["VIEW V"]),
            "CONSTANT T = {1, 2}\nCONSTANT M = m\nINIT I\nNEXT Mod!N\nVIEW V\n"
        );
        assert_eq!(Config::parse(&config.check()).unwrap(), config);
    }

    #[test]
    fn adr0471_i10_what_hides_states_is_an_error() {
        for (section, want) in [
            ("CONSTRAINT Small", "2: CONSTRAINT can leave out states"),
            ("CONSTRAINTS Small", "2: CONSTRAINTS can leave out"),
            ("ACTION_CONSTRAINT Small", "2: ACTION_CONSTRAINT can leave"),
            ("ACTION_CONSTRAINTS Small", "2: ACTION_CONSTRAINTS can"),
            ("SYMMETRY Perms", "2: SYMMETRY can leave out states"),
            ("VIEW v", "2: VIEW can leave out states"),
            ("TYPE T", "2: TYPE can leave out states"),
            ("TYPE_CONSTRAINT T", "2: TYPE_CONSTRAINT can leave"),
            ("CHECK_DEADLOCK FALSE", "2: without CHECK_DEADLOCK"),
            ("CONSTANT T <- Small", "2: 'T <- ..' hides the value of T"),
            ("CONSTANT Nat <- [M] Small", "2: cannot read '['"),
        ] {
            let text = format!("SPECIFICATION Spec\n{section}\n");
            let e = Config::parse(&text).unwrap_err();
            assert!(e.starts_with(want), "{section}: {e}");
        }
    }

    #[test]
    fn adr0471_i10_wrong_configurations_name_their_line() {
        for (text, want) in [
            ("", "1: expected either SPECIFICATION or both"),
            ("INIT I", "1: expected either SPECIFICATION or both"),
            ("SPECIFICATION S INIT I", "1: expected either"),
            ("SPECIFICATION S\nSPECIFICATION R", "2: a second SPEC"),
            ("SPECIFICATION", "1: a name is missing"),
            ("SPECIFICATION INIT", "1: expected a name, got 'INIT'"),
            ("Spec", "1: expected a section"),
            (
                "SPECIFICATION A B",
                "1: expected a section such as CONSTANT, got 'B'",
            ),
            ("CHECK_DEADLOCK 1", "1: expected TRUE or FALSE"),
            ("CONSTANT\nT = {1, 2", "2: '}' is missing"),
            ("CONSTANT T = {1 2}", "1: expected ',' or '}', got '2'"),
            ("CONSTANT T =", "1: a value is missing"),
            ("CONSTANT T = INIT", "1: cannot read the value at 'INIT'"),
            ("CONSTANT T = 99999999999", "1: cannot read the value at '9"),
            ("CONSTANT T = -1", "1: cannot read '-'"),
            ("CONSTANT F(1) = 2", "1: cannot read '('"),
            ("CONSTANT T 1", "1: expected 'T = <value>'"),
            (
                "CONSTANT T = \"a\\\" CONSTRAINT C\"",
                "1: cannot read this string",
            ),
            ("CONSTANT T = \"a\n\"", "1: cannot read this string"),
            ("\n(* (* *) SPECIFICATION S", "2: a comment without an end"),
            ("SPECIFICATION \u{ff33}", "1: cannot read '\u{ff33}'"),
        ] {
            let e = Config::parse(text).unwrap_err();
            assert!(e.starts_with(want), "{text:?}: {e}");
        }
    }
}
