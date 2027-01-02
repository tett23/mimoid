//! The `tla` lines: specifications that TLC checks for the constants of a configuration.

use crate::cache::{Cache, WorkDir};
use crate::check::OWN_SOURCE;
use crate::config::Config;
use crate::list::{ProofList, SpecRow};
use crate::sha256::Fields;
use crate::tlc::{self, Tlc};
use crate::{Outcome, ProofError, ProofMode};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// What makes the states that TLC visits depend on the search and not only on the specification.
/// `TLCSet("exit", TRUE)` even ends the search, without a message and without an error that is
/// there.
const ABOUT_THE_SEARCH: [&str; 5] = [
    "TLCSet",
    "TLCGet",
    "RandomElement",
    "JavaTime",
    "Randomization",
];

/// A specification with everything that TLC reads for it.
pub(crate) struct Spec {
    pub(crate) module: String,
    /// The text of each module below the directory of the specification that it can use.
    files: BTreeMap<String, String>,
    pub(crate) config: Config,
}

impl Spec {
    pub(crate) fn read(spec: &Path, config: &Path) -> Result<Self, String> {
        let module = module_of(spec).ok_or_else(|| {
            format!(
                "expected a specification <module>.tla, got '{}'",
                spec.display()
            )
        })?;
        let text = read(config)?;
        let config = Config::parse(&text).map_err(|e| format!("{}:{e}", config.display()))?;
        Ok(Self {
            files: files(spec, &module)?,
            module,
            config,
        })
    }

    /// The SHA-256 of everything that the result of a check depends on.
    fn key(&self, row: &SpecRow) -> [u8; 32] {
        self.key_with(row, tlc::VERSION, OWN_SOURCE)
    }

    fn key_with(&self, row: &SpecRow, version: &str, own: &[(&str, &str)]) -> [u8; 32] {
        let mut key = Fields::default();
        key.add("mimoid-proof").add("tla").add(version);
        key.count(own.len());
        for (name, text) in own {
            key.add(name).add(text);
        }
        key.add(&row.spec).add(&row.config).add(self.config.check());
        key.count(self.files.len());
        for (module, text) in &self.files {
            key.add(module).add(text);
        }
        key.sha256()
    }

    /// Writes the modules to `dir`, where TLC finds nothing else.
    pub(crate) fn write(&self, dir: &Path) -> Result<(), String> {
        (self.files.iter()).try_for_each(|(m, text)| write(&dir.join(format!("{m}.tla")), text))
    }

    pub(crate) fn has_module(&self, module: &str) -> bool {
        self.files.keys().any(|m| m.eq_ignore_ascii_case(module))
    }

    fn check(&self, tlc: &Tlc, work: &WorkDir) -> Result<(), String> {
        let dir = work.path();
        self.write(dir)?;
        let config = dir.join(format!("{}.cfg", self.module));
        write(&config, &self.config.check())?;
        tlc.run(dir, &self.module).map(|_| ())
    }
}

/// Checks the specifications of `list`.
pub(crate) fn check(list: &ProofList, mode: ProofMode) -> Result<Vec<Outcome>, ProofError> {
    let (specs, errors): (Vec<_>, Vec<_>) = (list.specs.iter())
        .map(|row| {
            let [spec, config] = [&row.spec, &row.config].map(|f| list.dir().join(f));
            Spec::read(&spec, &config).map_err(|e| list.at(row.line, &e))
        })
        .partition(Result::is_ok);
    ProofError::unless_empty(errors.into_iter().filter_map(Result::err).collect())?;
    let cache = Cache::of(list.dir());
    let specs: Vec<(&SpecRow, Spec, bool)> = (list.specs.iter())
        .zip(specs.into_iter().flatten())
        .map(|(row, spec)| {
            let known = mode == ProofMode::Changed && cache.spec_passed(&spec.key(row));
            (row, spec, known)
        })
        .collect();
    let todo = specs.iter().filter(|(_, _, known)| !known).count();
    if todo > 0 {
        let tlc = Tlc::find().map_err(|e| {
            let (path, n) = (list.path.display(), crate::count(todo, "specification"));
            ProofError::one(format!("{path}: {n} not checked: {e}"))
        })?;
        let errors = (specs.iter().filter(|(_, _, known)| !known)).filter_map(|(row, spec, _)| {
            let result = (cache.work())
                .and_then(|work| spec.check(&tlc, &work))
                .map_err(|e| {
                    let (spec, config) = (&row.spec, &row.config);
                    list.at(row.line, &format!("{spec} fails with {config}: {e}"))
                })
                .and_then(|()| cache.add_spec(&spec.key(row)));
            result.err()
        });
        ProofError::unless_empty(errors.collect())?;
    }
    let outcome = |(_, spec, known): &(&SpecRow, Spec, bool)| {
        let constants = spec.config.constants();
        let checked = Outcome::CheckedWithin { constants };
        match known {
            true => Outcome::Cached(Box::new(checked)),
            false => checked,
        }
    };
    Ok(specs.iter().map(outcome).collect())
}

/// The module in the file `spec`. TLA+ has the two names the same.
pub(crate) fn module_of(spec: &Path) -> Option<String> {
    let stem = spec
        .extension()
        .filter(|e| *e == "tla")
        .and(spec.file_stem());
    let stem = stem?.to_str()?;
    let good = stem.bytes().any(|b| b.is_ascii_alphabetic()) && stem.bytes().all(is_name_byte);
    good.then(|| stem.to_owned())
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The modules in the directory of `spec` whose names are anywhere in `spec` or in another such
/// module. This does not parse `EXTENDS` and `INSTANCE`, so it can find too many. It cannot miss
/// one: TLC gets only these, and fails when it needs another.
fn files(spec: &Path, module: &str) -> Result<BTreeMap<String, String>, String> {
    let dir = match spec.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let here: BTreeSet<String> = fs::read_dir(dir)
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
        .filter_map(|f| module_of(&f.ok()?.path()))
        .collect();
    let mut out = BTreeMap::new();
    let mut todo = vec![module.to_owned()];
    while let Some(m) = todo.pop() {
        if out.contains_key(&m) {
            continue;
        }
        let text = read(&dir.join(format!("{m}.tla")))?;
        let names = text.split(|c: char| !(c.is_ascii() && is_name_byte(c as u8)));
        for name in names {
            if ABOUT_THE_SEARCH.contains(&name) {
                return Err(format!(
                    "{}: a specification cannot use '{name}', which can hide states from TLC",
                    dir.join(format!("{m}.tla")).display()
                ));
            }
            todo.extend(here.get(name).cloned());
        }
        out.insert(m, text);
    }
    Ok(out)
}

pub(crate) fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

pub(crate) fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: fn() -> SpecRow = || SpecRow {
        line: 1,
        spec: "Lock.tla".to_owned(),
        config: "Lock.cfg".to_owned(),
    };

    fn dir(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mimoid-spec-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (f, text) in files {
            fs::write(dir.join(f), text).unwrap();
        }
        dir
    }

    #[test]
    fn adr0471_i5_each_part_changes_the_key_of_a_specification() {
        let config = "CONSTANT T = {1}\nSPECIFICATION Spec\n";
        let d = dir(
            "key",
            &[
                ("Lock.tla", "EXTENDS Naturals,\n  Base"),
                ("Base.tla", "INSTANCE Deep WITH T <- T"),
                ("Deep.tla", "1"),
                ("Other.tla", "1"),
                ("Lock.cfg", config),
            ],
        );
        let key = || {
            let spec = Spec::read(&d.join("Lock.tla"), &d.join("Lock.cfg")).unwrap();
            assert_eq!(spec.files.len(), 3);
            spec.key(&ROW())
        };
        let first = key();
        for (file, text, changes) in [
            ("Lock.tla", "EXTENDS Base \\* new", true),
            ("Base.tla", "INSTANCE Deep", true),
            ("Deep.tla", "2", true),
            ("Other.tla", "2", false),
            ("Lock.cfg", "CONSTANT T = {1, 2}\nSPECIFICATION Spec", true),
            (
                "Lock.cfg",
                "\\* new\nCONSTANT T={1} SPECIFICATION Spec",
                false,
            ),
        ] {
            let before = fs::read_to_string(d.join(file)).unwrap();
            fs::write(d.join(file), text).unwrap();
            assert_eq!(key() != first, changes, "{file}");
            fs::write(d.join(file), before).unwrap();
        }
        let spec = Spec::read(&d.join("Lock.tla"), &d.join("Lock.cfg")).unwrap();
        let other = |config: &str| SpecRow {
            config: config.to_owned(),
            ..ROW()
        };
        let keys = BTreeSet::from([
            spec.key_with(&ROW(), "2.19", &[("a", "1")]),
            spec.key_with(&ROW(), "2.20", &[("a", "1")]),
            spec.key_with(&ROW(), "2.19", &[("a", "2")]),
            spec.key_with(&other("Two.cfg"), "2.19", &[("a", "1")]),
        ]);
        assert_eq!(keys.len(), 4);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn adr0471_i9_files_that_cannot_be_read_are_errors() {
        let d = dir(
            "files",
            &[
                ("A.tla", ""),
                ("D.tla", "INSTANCE E"),
                ("E.tla", "x == T!TLCSet(\"exit\", TRUE)"),
                ("A.cfg", "SPECIFICATION S"),
                ("B.cfg", "\nX"),
            ],
        );
        for (spec, config, want) in [
            ("A.txt", "A.cfg", "expected a specification <module>.tla"),
            ("A b.tla", "A.cfg", "expected a specification <module>.tla"),
            ("C.tla", "A.cfg", "cannot read"),
            (
                "D.tla",
                "A.cfg",
                "E.tla: a specification cannot use 'TLCSet'",
            ),
            ("A.tla", "C.cfg", "cannot read"),
            ("A.tla", "B.cfg", "B.cfg:2: expected a section"),
        ] {
            let e = Spec::read(&d.join(spec), &d.join(config)).err().unwrap();
            assert!(e.contains(want), "{e}");
        }
        let _ = fs::remove_dir_all(d);
    }
}
