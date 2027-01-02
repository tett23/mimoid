//! `proofs.tsv`: which Lean proof belongs to which functions, and the TLA+ specifications.

use crate::ProofError;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// A list of proofs, read from a file. The Lean and TLA+ files are next to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofList {
    pub(crate) path: PathBuf,
    pub(crate) proofs: Vec<Row>,
    pub(crate) specs: Vec<SpecRow>,
    /// The functions of the `require` lines, with their lines.
    pub(crate) required: Vec<(usize, String)>,
}

/// A `lean` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) line: usize,
    /// In the order of the file, which is the order of the arguments of the statement.
    pub(crate) funcs: Vec<String>,
    pub(crate) statement: String,
    pub(crate) proof: String,
}

/// A `tla` line, with the files as the list names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpecRow {
    pub(crate) line: usize,
    pub(crate) spec: String,
    pub(crate) config: String,
}

impl ProofList {
    /// Reads the list at `path`. A wrong line, a line that is there twice, and a `require` line
    /// without a proof are errors.
    pub fn read(path: &Path) -> Result<Self, ProofError> {
        let text = fs::read_to_string(path)
            .map_err(|e| ProofError::one(format!("cannot read {}: {e}", path.display())))?;
        Self::parse(path, &text)
    }

    /// Like [`ProofList::read`], with the text of the file at `path`.
    pub fn parse(path: &Path, text: &str) -> Result<Self, ProofError> {
        let mut out = Self {
            path: path.to_owned(),
            proofs: Vec::new(),
            specs: Vec::new(),
            required: Vec::new(),
        };
        let mut errors = Vec::new();
        let mut seen: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
        for (n, line) in text.lines().enumerate() {
            let n = n + 1;
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let result = parse_line(n, line).and_then(|(key, entry)| match seen.insert(key, n) {
                Some(first) => Err(format!("the same as line {first}")),
                None => Ok(entry),
            });
            match result {
                Ok(Entry::Lean(row)) => out.proofs.push(row),
                Ok(Entry::Tla(row)) => out.specs.push(row),
                Ok(Entry::Require(func)) => out.required.push((n, func)),
                Err(e) => errors.push(out.at(n, &e)),
            }
        }
        if errors.is_empty() {
            let proved: BTreeSet<&String> = out.proofs.iter().flat_map(|r| &r.funcs).collect();
            errors.extend(
                out.required
                    .iter()
                    .filter(|(_, f)| !proved.contains(f))
                    .map(|(n, f)| out.at(*n, &format!("no proof for the required function '{f}'"))),
            );
        }
        ProofError::unless_empty(errors)?;
        Ok(out)
    }

    /// The number of theorems and specifications in the list.
    #[must_use]
    pub fn len(&self) -> usize {
        self.proofs.len() + self.specs.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The directory of the list.
    pub(crate) fn dir(&self) -> &Path {
        match self.path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        }
    }

    /// `message` with the place of line `line` in front.
    pub(crate) fn at(&self, line: usize, message: &str) -> String {
        format!("{}:{line}: {message}", self.path.display())
    }
}

enum Entry {
    Lean(Row),
    Tla(SpecRow),
    Require(String),
}

/// The entry of a line, and the columns that no other line may have.
fn parse_line(n: usize, line: &str) -> Result<((&str, &str, &str), Entry), String> {
    let columns: Vec<&str> = line.split('\t').collect();
    let [kind, target, statement, proof] = columns[..] else {
        return Err(format!(
            "expected 4 columns with tabs between them, got {}",
            columns.len()
        ));
    };
    if columns.iter().any(|c| c.trim() != *c || c.is_empty()) {
        return Err("a column is empty or has spaces around it".to_owned());
    }
    let key = (kind, target, statement);
    match kind {
        "lean" => {
            let funcs: Vec<String> = target.split(',').map(str::to_owned).collect();
            if target == "-" || funcs.iter().any(String::is_empty) {
                return Err(format!("expected function names, got '{target}'"));
            }
            for (what, name) in [("statement", statement), ("proof", proof)] {
                if crate::lean_name::parse(name).is_none_or(|parts| parts.len() < 2) {
                    return Err(format!(
                        "expected the {what} as <module>.<name>, got '{name}'"
                    ));
                }
            }
            let row = Row {
                line: n,
                funcs,
                statement: statement.to_owned(),
                proof: proof.to_owned(),
            };
            Ok((key, Entry::Lean(row)))
        }
        "require" if target == "-" || target.contains(',') => {
            Err(format!("expected one function name, got '{target}'"))
        }
        "require" if statement != "-" || proof != "-" => {
            Err("expected '-' in the last two columns of a require line".to_owned())
        }
        "require" => Ok((key, Entry::Require(target.to_owned()))),
        "tla" if target != "-" => Err("expected '-' in the second column of a tla line".to_owned()),
        "tla" if crate::spec::module_of(Path::new(statement)).is_none() => Err(format!(
            "expected a specification <module>.tla, got '{statement}'"
        )),
        "tla" => {
            let row = SpecRow {
                line: n,
                spec: statement.to_owned(),
                config: proof.to_owned(),
            };
            // One specification can have a line for each configuration.
            Ok(((kind, statement, proof), Entry::Tla(row)))
        }
        other => Err(format!(
            "unknown kind '{other}' (expected lean, require, or tla)"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<ProofList, String> {
        ProofList::parse(Path::new("p/proofs.tsv"), text).map_err(|e| e.to_string())
    }

    #[test]
    fn adr0471_i3_empty_list_has_no_proofs() {
        for text in ["", "\n", "# kind\ttarget\n\n"] {
            assert!(parse(text).unwrap().is_empty());
        }
    }

    #[test]
    fn adr0471_i11_lines_become_rows() {
        let list = parse(
            "# x\nlean\tA__f,A__g\tSpec.Two\tProof.two\r\nrequire\tA__g\t-\t-\n\
                   tla\t-\ta/L.tla\tL2.cfg\n",
        )
        .unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list.specs[0].line, 4);
        assert_eq!(list.specs[0].spec, "a/L.tla");
        assert_eq!(list.specs[0].config, "L2.cfg");
        assert_eq!(list.proofs[0].line, 2);
        assert_eq!(list.proofs[0].funcs, ["A__f", "A__g"]);
        assert_eq!(list.proofs[0].proof, "Proof.two");
        assert_eq!(list.required, [(3, "A__g".to_owned())]);
        assert_eq!(list.dir(), Path::new("p"));
    }

    #[test]
    fn adr0471_i11_wrong_lines_name_their_place() {
        for (text, want) in [
            ("lean\tf\tS.a", "p/proofs.tsv:1: expected 4 columns"),
            (
                "\nlean\tf\tS.a\tP.a\tx",
                "p/proofs.tsv:2: expected 4 columns",
            ),
            ("lean f S.a P.a", "p/proofs.tsv:1: expected 4 columns"),
            ("lean\t\tS.a\tP.a", "p/proofs.tsv:1: a column is empty"),
            (
                "lean\tf\tS.a \tP.a",
                "p/proofs.tsv:1: a column is empty or has spaces",
            ),
            (
                "lean\tf,\tS.a\tP.a",
                "p/proofs.tsv:1: expected function names",
            ),
            (
                "lean\t-\tS.a\tP.a",
                "p/proofs.tsv:1: expected function names",
            ),
            (
                "lean\tf\tSa\tP.a",
                "p/proofs.tsv:1: expected the statement as",
            ),
            (
                "lean\tf\tS.a\tP..a",
                "p/proofs.tsv:1: expected the proof as",
            ),
            ("rust\tf\tS.a\tP.a", "p/proofs.tsv:1: unknown kind 'rust'"),
            (
                "require\tf,g\t-\t-",
                "p/proofs.tsv:1: expected one function name",
            ),
            ("require\tf\tS.a\t-", "p/proofs.tsv:1: expected '-'"),
            (
                "tla\tf\tLock.tla\tLock.cfg",
                "p/proofs.tsv:1: expected '-' in the second column",
            ),
            (
                "tla\t-\tLock\tLock.cfg",
                "p/proofs.tsv:1: expected a specification <module>.tla, got 'Lock'",
            ),
            (
                "tla\t-\tA.tla\tA.cfg\ntla\t-\tA.tla\tB.cfg\ntla\t-\tA.tla\tA.cfg",
                "p/proofs.tsv:3: the same as line 1",
            ),
            (
                "lean\tf\tS.a\tP.a\nlean\tf\tS.a\tP.b",
                "p/proofs.tsv:2: the same as line 1",
            ),
            (
                "lean\tf\tS.a\tP.a\nrequire\tf\t-\t-\nrequire\tf\t-\t-",
                "p/proofs.tsv:3: the same as line 2",
            ),
        ] {
            let e = parse(text).unwrap_err();
            assert!(e.contains(want), "{text:?}: {e}");
        }
    }

    #[test]
    fn adr0471_i11_require_without_proof_fails() {
        let e = parse("require\tMain__solve\t-\t-\n").unwrap_err();
        assert_eq!(
            e,
            "p/proofs.tsv:1: no proof for the required function 'Main__solve'"
        );
    }
}
