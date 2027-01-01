//! Inventory-wide, static discovery. Unrecognized test definitions stay unresolved.

use crate::{adapters, cabal, inventory};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn candidates(
    root: &Path,
    directory: &Path,
    language: &str,
    result: &mut Vec<PathBuf>,
) -> Result<(), String> {
    for entry in
        fs::read_dir(directory).map_err(|error| format!("{}: {error}", directory.display()))?
    {
        let entry = entry.map_err(|error| error.to_string())?;
        let ty = entry.file_type().map_err(|error| error.to_string())?;
        let path = entry.path();
        let test_path = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("test");
        if ty.is_dir() && matches!(language, "ocaml" | "fsharp" | "koka") {
            if !matches!(
                entry.file_name().to_str(),
                Some(".git" | "_build" | "node_modules" | "target")
            ) {
                candidates(root, &path, language, result)?;
            }
            continue;
        }
        if !ty.is_file() {
            continue;
        }
        let extension = path.extension().and_then(|ext| ext.to_str());
        let matched = match language {
            "haskell" => extension == Some("cabal"),
            "scala3" => entry.file_name() == "build.sbt",
            "ocaml" => entry.file_name() == "dune" && test_path,
            "fsharp" => extension == Some("fsproj") && test_path,
            "koka" => extension == Some("kk") && test_path,
            "idris2" => extension == Some("ipkg"),
            _ => false,
        };
        if matched {
            result.push(path);
        }
    }
    Ok(())
}

fn target_for(
    language: &str,
    repository: &str,
    revision: &str,
    directory: &Path,
    definition: &Path,
) -> Result<String, String> {
    match language {
        "scala3"
            if repository == adapters::SCALACHECK_REPOSITORY
                && revision == adapters::SCALACHECK_REVISION =>
        {
            Ok("rootJVM".into())
        }
        "scala3" => Ok("testsJVM".into()),
        "ocaml" => Ok("release".into()),
        "fsharp" => Ok("net10.0".into()),
        "koka" => Ok(definition
            .strip_prefix(directory)
            .unwrap_or(definition)
            .with_extension("")
            .to_string_lossy()
            .into_owned()),
        "idris2" => Ok("native".into()),
        _ => Err(format!("unsupported language {language}")),
    }
}

fn inspect(
    language: &str,
    repository: &str,
    revision: &str,
    directory: &Path,
    definition: &Path,
    log: &mut impl Write,
) -> Result<(usize, usize), String> {
    if language == "haskell" {
        let manifest = fs::read_to_string(definition).map_err(|error| error.to_string())?;
        let mut counts = (0, 0);
        for suite in manifest
            .lines()
            .filter_map(|line| line.strip_prefix("test-suite "))
        {
            let outcome = cabal::inspect(definition, suite.trim(), "9.14.1");
            match outcome {
                Ok(selection) => {
                    counts.0 += 1;
                    writeln!(log, "{suite}: {}", selection.entry.display())
                }
                Err(error) => {
                    counts.1 += 1;
                    writeln!(log, "{suite}: {error}")
                }
            }
            .map_err(|error| error.to_string())?;
        }
        return Ok(counts);
    }
    let target = target_for(language, repository, revision, directory, definition)?;
    let counts = match adapters::inspect(language, definition, &target) {
        Ok(records) => {
            for (kind, value) in records {
                writeln!(log, "{kind}\t{value}").map_err(|error| error.to_string())?;
            }
            (1, 0)
        }
        Err(error) => {
            writeln!(log, "{error}").map_err(|error| error.to_string())?;
            (0, 1)
        }
    };
    Ok(counts)
}

pub fn discover(
    project: &Path,
    sources: &Path,
    output_directory: &Path,
    table: &mut impl Write,
) -> Result<(), String> {
    fs::create_dir(output_directory)
        .map_err(|error| format!("{}: {error}", output_directory.display()))?;
    writeln!(
        table,
        "language\trepository\trevision\tdiscovery\taccepted\trejected\texecution\tlog"
    )
    .map_err(|error| error.to_string())?;
    for row in inventory::read(project)? {
        let name = row.repository.replace('/', "__");
        let directory = sources.join(row.language).join(&name);
        let filename = format!("{}-{name}.log", row.language);
        let mut log = fs::File::create(output_directory.join(&filename))
            .map_err(|error| error.to_string())?;
        let mut counts = (0, 0);
        let state = match fs::read_to_string(directory.join(".fetched-rev")) {
            Ok(pin) if pin.trim() == row.revision => {
                let mut files = Vec::new();
                candidates(&directory, &directory, row.language, &mut files)?;
                files.sort();
                for file in &files {
                    writeln!(log, "definition\t{}", file.display())
                        .map_err(|error| error.to_string())?;
                    match inspect(
                        row.language,
                        &row.repository,
                        &row.revision,
                        &directory,
                        file,
                        &mut log,
                    ) {
                        Ok((accepted, rejected)) => {
                            counts.0 += accepted;
                            counts.1 += rejected;
                        }
                        Err(error) => {
                            writeln!(log, "{error}").map_err(|error| error.to_string())?;
                            counts.1 += 1;
                        }
                    }
                }
                match counts {
                    (0, 0) => "no-supported-test-definition",
                    (0, _) => "adapter-rejected",
                    _ => "static-metadata",
                }
            }
            Ok(_) => "revision-mismatch",
            Err(_) => "unavailable",
        };
        writeln!(
            table,
            "{}\t{}\t{}\t{}\t{}\t{}\tnot-run\t{}",
            row.language, row.repository, row.revision, state, counts.0, counts.1, filename
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static UNIQUE: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn root_adr0460_a3_preserves_other_discovery_rows() {
        let project = Path::new(env!("MIMOID_SOURCE_ROOT"));
        let rows = inventory::read(project).unwrap();
        assert_eq!(rows.len(), 120);

        let mut scalacheck_hits = 0usize;
        for row in &rows {
            if row.language == "haskell" {
                continue;
            }
            let dir = Path::new("/sources").join(row.language);
            let def = dir.join("build.sbt");
            let selected = target_for(row.language, &row.repository, &row.revision, &dir, &def)
                .unwrap();
            if row.language == "scala3"
                && row.repository == adapters::SCALACHECK_REPOSITORY
                && row.revision == adapters::SCALACHECK_REVISION
            {
                assert_eq!(selected, "rootJVM");
                scalacheck_hits += 1;
            } else {
                let expected = match row.language {
                    "scala3" => "testsJVM",
                    "ocaml" => "release",
                    "fsharp" => "net10.0",
                    "koka" => "build",
                    "idris2" => "native",
                    other => panic!("unexpected language {other}"),
                };
                assert_eq!(selected, expected, "{} {}", row.language, row.repository);
            }
        }
        assert_eq!(scalacheck_hits, 1);

        let base = std::env::temp_dir().join(format!(
            "mimoid-0460-a3-{}-{}",
            std::process::id(),
            UNIQUE.fetch_add(1, Ordering::Relaxed)
        ));
        let sources = base.join("sources");
        let scalacheck = sources.join("scala3/typelevel__scalacheck");
        let cats = sources.join("scala3/typelevel__cats");
        fs::create_dir_all(&scalacheck).unwrap();
        fs::create_dir_all(&cats).unwrap();

        let tests_jvm_sbt = "lazy val tests = crossProject(JSPlatform, JVMPlatform)\n  .dependsOn(testkit % Test)\n\nlazy val testkit = crossProject(JVMPlatform)\n  .dependsOn(core)\n";
        fs::write(
            scalacheck.join(".fetched-rev"),
            format!("{}\n", adapters::SCALACHECK_REVISION),
        )
        .unwrap();
        // Matches testsJVM syntax, so only the rootJVM profile rejects it due to missing project/.
        fs::write(scalacheck.join("build.sbt"), tests_jvm_sbt).unwrap();

        let cats_row = rows
            .iter()
            .find(|row| row.language == "scala3" && row.repository == "typelevel/cats")
            .unwrap();
        fs::write(cats.join(".fetched-rev"), format!("{}\n", cats_row.revision)).unwrap();
        fs::write(cats.join("build.sbt"), tests_jvm_sbt).unwrap();

        let mut table_one = Vec::new();
        let mut table_two = Vec::new();
        let logs_one = base.join("logs-1");
        let logs_two = base.join("logs-2");
        discover(project, &sources, &logs_one, &mut table_one).unwrap();
        discover(project, &sources, &logs_two, &mut table_two).unwrap();

        let first = String::from_utf8(table_one).unwrap();
        let second = String::from_utf8(table_two).unwrap();
        assert_eq!(first, second);

        let data_lines: Vec<&str> = first.lines().skip(1).collect();
        assert_eq!(data_lines.len(), 120);
        for line in &data_lines {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields.len(), 8, "{line}");
            assert_eq!(fields[6], "not-run", "{line}");
            match (fields[0], fields[1]) {
                ("scala3", "typelevel/scalacheck") => {
                    assert_eq!(fields[3], "adapter-rejected", "{line}");
                    assert_eq!(fields[4], "0", "{line}");
                    assert_eq!(fields[5], "1", "{line}");
                }
                ("scala3", "typelevel/cats") => {
                    assert_eq!(fields[3], "static-metadata", "{line}");
                    assert_eq!(fields[4], "1", "{line}");
                    assert_eq!(fields[5], "0", "{line}");
                }
                _ => {
                    assert_eq!(fields[3], "unavailable", "{line}");
                    assert_eq!(fields[4], "0", "{line}");
                    assert_eq!(fields[5], "0", "{line}");
                }
            }
        }
        let scalacheck_log =
            fs::read_to_string(logs_one.join("scala3-typelevel__scalacheck.log")).unwrap();
        assert!(scalacheck_log.contains("project:"), "{scalacheck_log}");

        fs::remove_dir_all(&base).unwrap();
    }
}
