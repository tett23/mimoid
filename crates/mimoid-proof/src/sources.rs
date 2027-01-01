//! The Lean files of the statements and the proofs, and the files that they import.

use crate::library;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// The names of Lean and of mimoid, which a file of the user cannot take.
const RESERVED: [&str; 7] = ["Mimoid", "Prog", "Goal", "Check", "Init", "Std", "Lean"];

/// A Lean file of the user.
pub(crate) struct Source {
    pub(crate) path: PathBuf,
    pub(crate) text: String,
    /// The modules of its `import` lines.
    imports: Vec<String>,
}

/// The Lean files below one directory that the list of proofs uses, by module.
pub(crate) struct Sources {
    dir: PathBuf,
    files: BTreeMap<String, Source>,
}

/// The module of a file, as in `import`, and the path of the file below its directory.
pub(crate) fn file_of(module: &str) -> PathBuf {
    PathBuf::from(format!("{}.lean", module.replace('.', "/")))
}

impl Sources {
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            files: BTreeMap::new(),
        }
    }

    pub(crate) fn get(&self, module: &str) -> &Source {
        &self.files[module]
    }

    /// The module that defines `name`: the file with the longest path that the name starts with.
    pub(crate) fn module_of(&self, name: &str) -> Result<String, String> {
        let parts = crate::lean_name::parse(name).unwrap_or_default();
        if parts
            .first()
            .is_some_and(|p| RESERVED.contains(&p.as_str()))
        {
            return Err(format!("'{name}': the name {} is taken", parts[0]));
        }
        (1..parts.len())
            .rev()
            .map(|n| parts[..n].join("."))
            .find(|m| is_module_name(m) && self.dir.join(file_of(m)).is_file())
            .ok_or_else(|| {
                let first = parts.first().map_or("", String::as_str);
                format!(
                    "no Lean file for '{name}': {} does not exist",
                    self.dir.join(format!("{first}.lean")).display()
                )
            })
    }

    /// Reads `module` and the files it imports.
    pub(crate) fn read(&mut self, module: &str) -> Result<(), String> {
        let mut todo = vec![module.to_owned()];
        while let Some(m) = todo.pop() {
            if self.files.contains_key(&m) {
                continue;
            }
            let path = self.dir.join(file_of(&m));
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            let imports = imports(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            todo.extend(imports.iter().filter(|i| self.is_file(i)).cloned());
            let source = Source {
                path,
                text,
                imports,
            };
            self.files.insert(m, source);
        }
        Ok(())
    }

    fn is_file(&self, module: &str) -> bool {
        let first = module.split('.').next().unwrap_or_default();
        !RESERVED.contains(&first) && self.dir.join(file_of(module)).is_file()
    }

    /// The files that `roots` need, each after the ones that it imports.
    pub(crate) fn order(&self, roots: &BTreeSet<String>) -> Result<Vec<&str>, String> {
        let mut done = Vec::new();
        for r in roots {
            self.visit(r, &mut Vec::new(), &mut done)?;
        }
        Ok(done)
    }

    fn visit<'a>(
        &'a self,
        module: &str,
        open: &mut Vec<&'a str>,
        done: &mut Vec<&'a str>,
    ) -> Result<(), String> {
        let Some((name, source)) = self.files.get_key_value(module) else {
            return Ok(()); // A module of Lean or of mimoid.
        };
        if done.contains(&name.as_str()) {
            return Ok(());
        }
        if open.contains(&name.as_str()) {
            return Err(format!(
                "{}: the file imports itself",
                source.path.display()
            ));
        }
        open.push(name);
        for i in &source.imports {
            self.visit(i, open, done)?;
        }
        open.pop();
        done.push(name);
        Ok(())
    }

    /// Checks the files that `statement` needs, which people read to know what was proved.
    pub(crate) fn check_statement(
        &self,
        statement: &str,
        proofs: &BTreeSet<String>,
    ) -> Result<(), String> {
        for m in self.order(&BTreeSet::from([statement.to_owned()]))? {
            let source = self.get(m);
            let path = source.path.display();
            if proofs.contains(m) {
                return Err(match m == statement {
                    true => format!("{path}: a statement and a proof are in the same file"),
                    false => format!(
                        "{}: the file of a statement imports the file of a proof, {path}",
                        self.get(statement).path.display()
                    ),
                });
            }
            // A statement about a function that the list does not name would not change the key
            // when that function changes.
            if source.imports.iter().any(|i| i == "Prog") {
                return Err(format!(
                    "{path}: a statement gets the program as its argument and cannot import Prog"
                ));
            }
            // Code that Lean runs while it reads a file needs its compiler interface.
            if let Some(i) = (source.imports.iter()).find(|i| i.split('.').next() == Some("Lean")) {
                return Err(format!("{path}: a statement cannot import {i}"));
            }
            if let Some(word) = forbidden_word(&source.text) {
                return Err(format!("{path}: a statement cannot use '{word}'"));
            }
        }
        Ok(())
    }
}

/// Whether `module` can be both a path and a Lean name without quotes.
fn is_module_name(module: &str) -> bool {
    module.split('.').all(|p| {
        p.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && p.chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '\'')
    })
}

/// The modules that the `import` lines of `text` name. A file that this reads in another way than
/// Lean does not pass: only the files found here are where Lean looks for them.
fn imports(text: &str) -> Result<Vec<String>, String> {
    let code = without_comments(text);
    let mut words = code.split_whitespace().peekable();
    if words.peek() == Some(&"module") {
        words.next();
    }
    if words.peek() == Some(&"prelude") {
        return Err("a file with 'prelude' is not supported".to_owned());
    }
    let mut out = Vec::new();
    loop {
        while matches!(words.peek(), Some(&("public" | "meta"))) {
            words.next();
        }
        if words.next() != Some("import") {
            return Ok(out);
        }
        if words.peek() == Some(&"all") {
            words.next();
        }
        let name = words.next().unwrap_or_default();
        let first = name.split('.').next().unwrap_or_default();
        if !is_module_name(name) {
            return Err(format!("cannot read the import of '{name}'"));
        }
        if first == "Goal" || first == "Check" {
            return Err(format!("a file cannot import {first}, which mimoid writes"));
        }
        if first == "Mimoid" && !library::MODULES.iter().any(|(m, _)| *m == name) {
            return Err(format!("mimoid has no module {name}"));
        }
        out.push(name.to_owned());
    }
}

/// The words that make what runs differ from what the logic says.
const RUNS_ANOTHER: &[&str] = &["implemented_by", "extern", "unsafe", "partial"];

/// The words with which a file reads something that is not in the key of the cache, or runs code
/// that can.
const READS_MORE: &[&str] = &[
    "include_str",
    "include_bytes",
    "includeStr",
    "includeBytes",
    "initialize",
    "builtin_initialize",
    "#eval",
    "run_cmd",
    "run_elab",
    "run_meta",
    "run_tac",
    "by_elab",
    "elab",
    "elab_rules",
    "simproc",
    "dsimproc",
    "simproc_decl",
    "dsimproc_decl",
    "load_dynlib",
    "IO",
];

/// A word of `text` that the file of a statement cannot use. This looks into strings as well,
/// because one such as `s!"{..}"` can contain code.
pub(crate) fn forbidden_word(text: &str) -> Option<&'static str> {
    first_word(text, RUNS_ANOTHER.iter().chain(READS_MORE))
}

/// The first of `words` that `text` has outside of its comments.
pub(crate) fn first_word<'a>(
    text: &str,
    mut words: impl Iterator<Item = &'a &'static str>,
) -> Option<&'static str> {
    let code = without_comments(text);
    let found: BTreeSet<&str> = code
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '#')
        .collect();
    words.find(|w| found.contains(*w)).copied()
}

/// `text` with a space for each comment. What starts like a comment after a quote in the same line
/// can be in a string inside a string, so it stays.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let quoted = || out.rsplit('\n').next().is_some_and(|l| l.contains('"'));
        let comment = (rest.starts_with("--") || rest.starts_with("/-")) && !quoted();
        if comment {
            let len = match rest.starts_with("--") {
                true => rest.find('\n').unwrap_or(rest.len()),
                false => block_comment(rest),
            };
            out.push(' ');
            rest = &rest[len..];
            continue;
        }
        let in_name = out.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '\'');
        let len = match c {
            '\'' if rest.starts_with("'\"'") => 3,
            '\'' if rest.starts_with("'\\\"'") => 4,
            '"' => string_literal(rest),
            'r' if !in_name => raw_string(rest).unwrap_or(1),
            _ => c.len_utf8(),
        };
        out.push_str(&rest[..len]);
        rest = &rest[len..];
    }
    out
}

/// The length of the literal `r".."` or `r#".."#` at the start of `text`, in which `\` is a
/// character like others.
fn raw_string(text: &str) -> Option<usize> {
    let marks = text[1..].bytes().take_while(|b| *b == b'#').count();
    let inside = text[1 + marks..].strip_prefix('"')?;
    let end = format!("\"{}", "#".repeat(marks));
    let len = inside.find(&end).map_or(inside.len(), |n| n + end.len());
    Some(2 + marks + len)
}

/// The length of the comment at the start of `text`. Comments nest.
fn block_comment(text: &str) -> usize {
    let (mut depth, mut at) = (0usize, 0);
    while at < text.len() {
        let step = match text.as_bytes()[at..] {
            [b'/', b'-', ..] => {
                depth += 1;
                2
            }
            [b'-', b'/', ..] => {
                depth -= 1;
                2
            }
            _ => 1,
        };
        at += step;
        if depth == 0 {
            return at;
        }
    }
    text.len()
}

fn string_literal(text: &str) -> usize {
    let mut escaped = false;
    for (i, b) in text.bytes().enumerate().skip(1) {
        match b {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return i + 1,
            _ => {}
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0471_i5_imports_are_found() {
        let text = "/- a /- b -/ import No -/\nmodule -- import No\n\nimport Mimoid.Spec\n\
                    public import A.B  import all C /-! doc -/\n\
                    meta import D\ndef x := 1\nimport No";
        assert_eq!(imports(text).unwrap(), ["Mimoid.Spec", "A.B", "C", "D"]);
        assert_eq!(imports("").unwrap(), [""; 0]);
        for (bad, want) in [
            ("prelude\nimport A", "prelude"),
            ("import «A b»", "cannot read the import"),
            ("import Goal", "cannot import Goal"),
            ("import Mimoid.None", "no module Mimoid.None"),
            ("import", "cannot read the import"),
        ] {
            assert!(imports(bad).unwrap_err().contains(want), "{bad}");
        }
    }

    #[test]
    fn adr0471_i2_words_that_change_what_runs_are_found() {
        for good in [
            "/- partial -/ def x := 1 -- extern",
            "def partially := '\"' -- partial",
            "def x := Op.eval -- #eval",
            "def x := '\\\"' /- \n partial -/",
        ] {
            let found = forbidden_word(good);
            // A quote keeps what follows it in its line.
            assert!(found.is_none() || good.contains('"'), "{good}: {found:?}");
        }
        for (bad, want) in [
            ("def c := '\"'\npartial def f := f", "partial"),
            ("@[implemented_by g] def f := 1", "implemented_by"),
            ("@[extern \"c\"] def f := 1", "extern"),
            ("unsafe def f := 1", "unsafe"),
            ("def a := r\"\\\"\npartial def f := f -- \"", "partial"),
            ("def a := r#\"\"\\\"#\npartial def f := f -- \"", "partial"),
        ] {
            assert_eq!(forbidden_word(bad), Some(want), "{bad}");
        }
    }

    #[test]
    fn adr0471_i5_ways_to_read_more_are_found() {
        for (bad, want) in [
            ("def a := include_str \"a.txt\"", "include_str"),
            ("def a := include_bytes \"a.txt\"", "include_bytes"),
            ("initialize x : Nat ← pure 1", "initialize"),
            ("run_cmd pure ()", "run_cmd"),
            ("#eval 1", "#eval"),
            ("#eval! 1", "#eval"),
            ("def a := s!\"{include_str \"a\"}\"", "include_str"),
            (
                "def a := s!\"{f \"--\" ++ include_str \"a\"}\"",
                "include_str",
            ),
            ("elab \"a\" : term => f", "elab"),
        ] {
            assert_eq!(forbidden_word(bad), Some(want), "{bad}");
        }
        assert_eq!(forbidden_word("def eval := Op.eval"), None);
    }

    #[test]
    fn adr0471_i2_library_has_no_such_word() {
        for (name, text) in library::MODULES {
            assert_eq!(forbidden_word(text), None, "{name}");
            assert_eq!(imports(text).err(), None, "{name}");
        }
        assert!(
            library::MODULES
                .iter()
                .any(|(m, _)| *m == library::SPEC_MODULE)
        );
    }
}
