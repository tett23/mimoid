use std::{
    collections::{BTreeSet, HashSet},
    fs,
    path::Path,
};

pub const LANGUAGES: [&str; 6] = ["haskell", "scala3", "ocaml", "fsharp", "koka", "idris2"];

#[derive(Debug)]
pub struct Library {
    pub language: &'static str,
    pub repository: String,
    pub revision: String,
}

pub fn read(root: &Path) -> Result<Vec<Library>, String> {
    let mut libraries = Vec::new();
    for language in LANGUAGES {
        let path = root
            .join("languages")
            .join(language)
            .join("popular-libs.tsv");
        let input =
            fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let mut seen = HashSet::new();
        for (offset, row) in input.lines().skip(1).enumerate() {
            let mut fields = row.split('\t');
            let repository = fields.next().unwrap_or_default();
            let revision = fields.next().unwrap_or_default();
            let valid_repository = repository.split('/').count() == 2
                && repository.split('/').all(|part| {
                    !part.is_empty()
                        && part != "."
                        && part != ".."
                        && part
                            .bytes()
                            .all(|ch| ch.is_ascii_alphanumeric() || b"._-".contains(&ch))
                });
            if !valid_repository
                || revision.len() != 40
                || !revision.bytes().all(|ch| ch.is_ascii_hexdigit())
                || !seen.insert(repository.to_ascii_lowercase())
            {
                return Err(format!(
                    "{}:{}: invalid or duplicate pinned repository",
                    path.display(),
                    offset + 2
                ));
            }
            libraries.push(Library {
                language,
                repository: repository.into(),
                revision: revision.into(),
            });
        }
        if seen.len() != 20 {
            return Err(format!(
                "{}: expected 20 pinned repositories, found {}",
                path.display(),
                seen.len()
            ));
        }
    }
    Ok(libraries)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Summary {
    pub upstream_passed: usize,
    pub smoke_passed: usize,
    pub complete: bool,
}

pub fn summarize(libraries: &[Library], finalized: &str) -> Result<Summary, String> {
    let known: BTreeSet<_> = libraries
        .iter()
        .map(|row| (row.language, row.repository.as_str(), row.revision.as_str()))
        .collect();
    let mut seen = BTreeSet::new();
    let mut upstream_passed = 0;
    let mut smoke_passed = 0;
    for (index, line) in finalized.lines().enumerate() {
        let fields: Vec<_> = line.split('\t').collect();
        let [language, repository, revision, status, provenance] = fields.as_slice() else {
            return Err(format!("invalid finalized record at line {}", index + 1));
        };
        let identity = (*language, *repository, *revision);
        if !known.contains(&identity) || !seen.insert(identity) || provenance.trim().is_empty() {
            return Err(format!(
                "unknown, duplicate or unsupported result at line {}",
                index + 1
            ));
        }
        match *status {
            "upstream-pass" => upstream_passed += 1,
            "smoke-pass" => smoke_passed += 1,
            "unmet" => (),
            _ => return Err(format!("invalid finalized status at line {}", index + 1)),
        }
    }
    Ok(Summary {
        upstream_passed,
        smoke_passed,
        complete: known.len() == 120 && upstream_passed + smoke_passed == 120,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0357_i1_a1_checks_pinned_inventory() {
        let root = Path::new(env!("MIMOID_SOURCE_ROOT"));
        let inventory = read(root).unwrap();
        assert_eq!(inventory.len(), 120);
        assert_eq!(
            inventory
                .iter()
                .filter(|row| row.language == "ocaml")
                .count(),
            20
        );
        assert!(
            inventory
                .iter()
                .all(|row| row.repository.contains('/') && row.revision.len() == 40)
        );
    }
    #[test]
    fn adr0357_i7_a4_checks_combined_completion() {
        let libraries = read(Path::new(env!("MIMOID_SOURCE_ROOT"))).unwrap();
        let rows: Vec<_> = libraries
            .iter()
            .enumerate()
            .map(|(index, library)| {
                let status = if index == 119 {
                    "smoke-pass"
                } else {
                    "upstream-pass"
                };
                format!(
                    "{}\t{}\t{}\t{}\tfixture",
                    library.language, library.repository, library.revision, status
                )
            })
            .collect();
        assert_eq!(
            summarize(&libraries, &rows.join("\n")),
            Ok(Summary {
                upstream_passed: 119,
                smoke_passed: 1,
                complete: true,
            })
        );
        assert!(
            !summarize(&libraries, &rows[..119].join("\n"))
                .unwrap()
                .complete
        );
        assert!(summarize(&libraries, &format!("{}\n{}", rows[0], rows[0])).is_err());
    }
}
