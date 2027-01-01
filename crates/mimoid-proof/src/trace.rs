//! Records of runs: whether what a program did is a behavior of a specification.
//!
//! TLC visits the states of the specification with its own steps, and from the n-th state only
//! the steps that the n-th line of the record allows. So the depth of the search says how many
//! lines it could follow.

use crate::cache::WorkDir;
use crate::config::is_number;
use crate::spec::{Spec, read, write};
use crate::tlc::Tlc;
use crate::{ProofError, count};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

/// The module for TLC. All names in it start with this, because it shares them with the
/// specification.
const MODULE: &str = "MimoidTrace";
/// What the name of a definition for a record starts with. A record cannot name others, so a word
/// such as `Next`, which allows every step, has no meaning in it.
const PREFIX: &str = "Log_";

/// One line of a record.
#[derive(Debug, PartialEq, Eq)]
struct Action<'a> {
    name: &'a str,
    /// The other words, as TLA+ values.
    args: Vec<String>,
}

/// Checks that the record in the file `log` is a behavior of `spec`. The result is the line to
/// show to the user.
pub fn check_trace(spec: &Path, config: &Path, log: &Path) -> Result<String, ProofError> {
    follow(spec, config, log).map_err(ProofError::one)
}

fn follow(spec_path: &Path, config: &Path, log: &Path) -> Result<String, String> {
    let text = read(log)?;
    let (name, log) = (spec_path.display(), log.display());
    let actions = actions(&text).map_err(|e| format!("{log}{e}"))?;
    let spec = Spec::read(spec_path, config)?;
    if spec.has_module(MODULE) {
        return Err(format!("{name}: the name {MODULE} is taken"));
    }
    let tlc = Tlc::find()?;
    let work = WorkDir::temporary()?;
    spec.write(work.path())?;
    let file = |ending: &str| work.path().join(format!("{MODULE}.{ending}"));
    write(&file("tla"), &module(&spec.module, &actions))?;
    let lines = [
        &format!("VIEW {MODULE}View"),
        &format!("ACTION_CONSTRAINT {MODULE}Step"),
        // The record ends where the program ended.
        "CHECK_DEADLOCK FALSE",
    ];
    write(&file("cfg"), &spec.config.with(&lines))?;
    let depth = (tlc.run(work.path(), MODULE)).map_err(|e| {
        format!(
            "{name} cannot follow {log}: {e}\n(a record needs the definition vars, the tuple of \
             all variables, and a definition {PREFIX}<action> for each action)"
        )
    })?;
    let within = match spec.config.constants() {
        none if none.is_empty() => "no constants".to_owned(),
        constants => constants,
    };
    // The first state comes before the first line.
    if depth == actions.len() + 1 {
        let steps = count(actions.len(), "step");
        return Ok(format!(
            "trace: {name} allows the {steps} of {log} within {within}; this shows nothing about \
             other runs"
        ));
    }
    let line = text.lines().nth(depth - 1).unwrap_or_default();
    Err(format!(
        "{log}:{depth}: {name} does not allow this step here within {within}: {line}"
    ))
}

/// The lines of a record. An error starts with the place.
fn actions(text: &str) -> Result<Vec<Action<'_>>, String> {
    if text.trim().is_empty() {
        return Err(": the record is empty".to_owned());
    }
    if !text.ends_with('\n') {
        let n = text.lines().count();
        return Err(format!(
            ":{n}: the last line has no end, so the record is cut"
        ));
    }
    (text.lines().enumerate())
        .map(|(n, line)| action(line).map_err(|e| format!(":{}: {e}", n + 1)))
        .collect()
}

fn action(line: &str) -> Result<Action<'_>, String> {
    let plain = |c: char| c.is_ascii_graphic() && c != '"' && c != '\\';
    if let Some(c) = line.chars().find(|c| !plain(*c) && *c != ' ') {
        return Err(format!("a record cannot have the character {c:?}"));
    }
    let mut words = line.split(' ').filter(|w| !w.is_empty());
    let name = words.next().ok_or("expected an action")?;
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(format!("'{name}' cannot be the name of an action"));
    }
    let args = words.map(value).collect::<Result<_, _>>()?;
    Ok(Action { name, args })
}

/// A word as a TLA+ value: a number if it looks like one, and else a string.
fn value(word: &str) -> Result<String, String> {
    let digits = word.strip_prefix('-').unwrap_or(word);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(format!("\"{word}\""));
    }
    match is_number(digits) {
        false => Err(format!("{word} is too large for TLC")),
        true if digits == word => Ok(word.to_owned()),
        true => Ok(format!("{MODULE}Integers!-(0, {digits})")),
    }
}

/// The module that lets `spec` take only the steps of `actions`.
fn module(spec: &str, actions: &[Action<'_>]) -> String {
    let mut kinds: BTreeMap<(&str, usize), usize> = BTreeMap::new();
    for a in actions {
        let next = kinds.len() + 1;
        kinds.entry((a.name, a.args.len())).or_insert(next);
    }
    let rows: Vec<String> = (actions.iter())
        .map(|a| {
            let kind = kinds[&(a.name, a.args.len())].to_string();
            let row: Vec<&str> = [kind.as_str()]
                .into_iter()
                .chain(a.args.iter().map(String::as_str))
                .collect();
            format!("<<{}>>", row.join(", "))
        })
        .collect();
    let cases: Vec<String> = (kinds.iter())
        .map(|((name, n), kind)| {
            let args: Vec<String> = (0..*n).map(|i| format!("{MODULE}Row[{}]", i + 2)).collect();
            let args = match args.is_empty() {
                true => String::new(),
                false => format!("({})", args.join(", ")),
            };
            format!("{MODULE}Row[1] = {kind} -> {PREFIX}{name}{args}")
        })
        .collect();
    let mut out = String::new();
    write!(
        out,
        "---- MODULE {MODULE} ----\n\
         EXTENDS {spec}\n\
         {MODULE}TLC == INSTANCE TLC\n\
         {MODULE}Integers == INSTANCE Integers\n\
         {MODULE}Log == <<\n{rows}\n>>\n\
         {MODULE}Step ==\n\
         \x20 LET {MODULE}Line == {MODULE}TLC!TLCGet(\"level\") IN\n\
         \x20 /\\ {MODULE}Line \\in DOMAIN {MODULE}Log\n\
         \x20 /\\ LET {MODULE}Row == {MODULE}Log[{MODULE}Line] IN\n\
         \x20    CASE {cases}\n\
         {MODULE}View == <<vars, {MODULE}TLC!TLCGet(\"level\")>>\n\
         ====\n",
        rows = rows.join(",\n"),
        cases = cases.join("\n       [] "),
    )
    .expect("a string takes everything");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0471_a8_lines_become_actions() {
        let read = actions("Enter 1\r\nMove  a-b 1.5 -2 -\n9 TRUE\n").unwrap();
        let want = [
            ("Enter", vec!["1"]),
            (
                "Move",
                vec!["\"a-b\"", "\"1.5\"", "MimoidTraceIntegers!-(0, 2)", "\"-\""],
            ),
            ("9", vec!["\"TRUE\""]),
        ]
        .map(|(name, args)| Action {
            name,
            args: args.into_iter().map(str::to_owned).collect(),
        });
        assert_eq!(read, want);
    }

    #[test]
    fn adr0471_a8_lines_that_are_no_action_are_errors() {
        for (text, want) in [
            ("", ": the record is empty"),
            (" \n\n", ": the record is empty"),
            ("Enter 1\nLeave 1", ":2: the last line has no end"),
            ("Enter 1\n\nLeave 1\n", ":2: expected an action"),
            ("Enter(1)\n", ":1: 'Enter(1)' cannot be the name"),
            ("Enter, 1\n", ":1: 'Enter,' cannot be the name"),
            ("A \"1\"\n", ":1: a record cannot have the character '\"'"),
            ("A \\*\n", ":1: a record cannot have the character '\\\\'"),
            ("A\t1\n", ":1: a record cannot have the character '\\t'"),
            ("A \u{0}\n", ":1: a record cannot have the character '\\0'"),
            ("A \u{ff11}\n", ":1: a record cannot have the character"),
            ("\u{feff}A\n", ":1: a record cannot have the character"),
            ("A 2147483648\n", ":1: 2147483648 is too large"),
            ("A -99999999999999999999\n", ":1: -99999999999999999999 is"),
        ] {
            let e = actions(text).unwrap_err();
            assert!(e.starts_with(want), "{text:?}: {e}");
        }
    }

    #[test]
    fn adr0471_a8_words_stay_values_in_the_module() {
        let actions = actions("Enter >>,<<1,1>>\nEnter 2\nLeave\n").unwrap();
        let text = module("Lock", &actions);
        assert!(
            text.contains("<<1, \">>,<<1,1>>\">>,\n<<1, 2>>,\n<<2>>\n"),
            "{text}"
        );
        assert!(
            text.contains("= 1 -> Log_Enter(MimoidTraceRow[2])"),
            "{text}"
        );
        assert!(text.contains("= 2 -> Log_Leave\n"), "{text}");
    }
}
