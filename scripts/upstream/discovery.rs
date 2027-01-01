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

fn inspect(
    language: &str,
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
    let target = match language {
        "scala3" => "testsJVM".into(),
        "ocaml" => "release".into(),
        "fsharp" => "net10.0".into(),
        "koka" => definition
            .strip_prefix(directory)
            .unwrap_or(definition)
            .with_extension("")
            .to_string_lossy()
            .into_owned(),
        "idris2" => "native".into(),
        _ => return Err(format!("unsupported language {language}")),
    };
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
                    match inspect(row.language, &directory, file, &mut log) {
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
