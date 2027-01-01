//! Data-only extraction of the simple Cabal library and test-suite stanzas used
//! by the pinned Parsec slice. This module never invokes Cabal or Setup.hs.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug)]
pub(crate) struct Selection {
    pub(crate) entry: PathBuf,
    pub(crate) test_sources: Vec<PathBuf>,
    pub(crate) test_dependencies: Vec<String>,
    pub(crate) library_sources: Vec<PathBuf>,
    pub(crate) library_dependencies: Vec<String>,
    pub(crate) language: String,
    pub(crate) library_language: String,
    pub(crate) test_extensions: Vec<String>,
    pub(crate) library_extensions: Vec<String>,
    pub(crate) test_other_extensions: Vec<String>,
    pub(crate) library_other_extensions: Vec<String>,
    pub(crate) ignored_warning_flags: Vec<String>,
    pub(crate) provenance: String,
}

type Fields = BTreeMap<String, Vec<String>>;

fn field(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    if !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        Some((key, value.trim()))
    } else {
        None
    }
}

fn version(text: &str) -> Result<Vec<u32>, String> {
    let mut parts: Vec<u32> = text
        .split('.')
        .map(|part| {
            part.parse()
                .map_err(|_| format!("unsupported GHC version {text}"))
        })
        .collect::<Result<_, _>>()?;
    while parts.last() == Some(&0) {
        parts.pop();
    }
    Ok(parts)
}

fn condition(text: &str, ghc: &[u32]) -> Result<bool, String> {
    let unsupported = || format!("unsupported Cabal condition {text}");
    let expression = text
        .strip_prefix("if impl(ghc ")
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(unsupported)?;
    for cmp in ["<=", ">=", "==", "<", ">"] {
        if let Some(bound) = expression.strip_prefix(cmp) {
            let bound = version(bound.trim())?;
            return Ok(match cmp {
                "<=" => ghc <= bound.as_slice(),
                ">=" => ghc >= bound.as_slice(),
                "==" => ghc == bound.as_slice(),
                "<" => ghc < bound.as_slice(),
                ">" => ghc > bound.as_slice(),
                _ => unreachable!(),
            });
        }
    }
    Err(unsupported())
}

fn section<'a>(
    rows: &'a [(usize, &str)],
    name: &str,
) -> Result<(usize, &'a [(usize, &'a str)]), String> {
    let mut matches = rows
        .iter()
        .enumerate()
        .filter(|(_, (_, line))| *line == name);
    let (offset, &(line_no, _)) = matches
        .next()
        .ok_or_else(|| format!("missing Cabal stanza {name}"))?;
    if matches.next().is_some() {
        return Err(format!("duplicate Cabal stanza {name}"));
    }
    let end = rows[offset + 1..]
        .iter()
        .position(|(_, line)| !line.starts_with(' '))
        .map_or(rows.len(), |length| offset + 1 + length);
    Ok((line_no, &rows[offset + 1..end]))
}

fn fields(rows: &[(usize, &str)], ghc: &[u32]) -> Result<Fields, String> {
    let mut output = Fields::new();
    let Some((_, first)) = rows.first() else {
        return Ok(output);
    };
    let base_indent = first.len() - first.trim_start().len();
    let mut branch = None::<(bool, bool)>;
    let mut index = 0;
    while let Some(&(line_no, line)) = rows.get(index) {
        let text = line.trim_start();
        let indent = line.len() - text.len();
        index += 1;
        if indent == base_indent {
            if let Some((selected, false)) = branch
                && text == "else"
            {
                branch = Some((!selected, true));
                continue;
            }
            branch = None;
            if text.starts_with("if ") {
                branch = Some((
                    condition(text, ghc).map_err(|error| format!("line {line_no}: {error}"))?,
                    false,
                ));
                continue;
            }
        }
        let (key, value) = field(text)
            .ok_or_else(|| format!("line {line_no}: unsupported Cabal stanza item {text}"))?;
        let mut value = value.to_owned();
        while let Some(&(_, next)) = rows.get(index) {
            let part = next.trim_start();
            if next.len() - part.len() <= indent {
                break;
            }
            if part.starts_with("if ") || part == "else" || field(part).is_some() {
                return Err(format!(
                    "line {}: unsupported nested Cabal item {part}",
                    rows[index].0
                ));
            }
            value.push(' ');
            value.push_str(part);
            index += 1;
        }
        if branch.is_none_or(|(selected, _)| selected) {
            if !matches!(
                key,
                "hs-source-dirs"
                    | "exposed-modules"
                    | "other-modules"
                    | "main-is"
                    | "type"
                    | "build-depends"
                    | "default-language"
                    | "default-extensions"
                    | "other-extensions"
                    | "ghc-options"
            ) {
                return Err(format!("line {line_no}: unsupported Cabal field {key}"));
            }
            output.entry(key.into()).or_default().push(value);
        }
    }
    Ok(output)
}

fn required<'a>(fields: &'a Fields, key: &str) -> Result<&'a str, String> {
    match fields.get(key).map(Vec::as_slice) {
        Some([value]) if !value.trim().is_empty() => Ok(value),
        _ => Err(format!("expected exactly one nonempty {key} field")),
    }
}

fn many<'a>(fields: &'a Fields, key: &str) -> impl Iterator<Item = &'a str> {
    fields.get(key).into_iter().flatten().map(String::as_str)
}

fn words<'a>(fields: &'a Fields, key: &str) -> impl Iterator<Item = &'a str> {
    many(fields, key).flat_map(|value| {
        value
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|word| !word.is_empty())
    })
}

fn dependency_specs(fields: &Fields) -> Result<Vec<String>, String> {
    let mut output = Vec::new();
    for value in many(fields, "build-depends") {
        for dependency in value.split(',') {
            let dependency = dependency.trim();
            let name = dependency
                .split_ascii_whitespace()
                .next()
                .ok_or("empty Cabal dependency")?;
            if !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            {
                return Err(format!("unsupported Cabal dependency {dependency}"));
            }
            output.push(dependency.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    Ok(output)
}

fn checked_path(root: &Path, sub: &Path) -> Result<PathBuf, String> {
    if sub.as_os_str().is_empty()
        || sub
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!("unsupported Cabal source path {}", sub.display()));
    }
    let path = root.join(sub);
    let real = fs::canonicalize(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !real.starts_with(root) {
        return Err(format!("Cabal input leaves repository: {}", path.display()));
    }
    Ok(real)
}

fn source_dirs(root: &Path, fields: &Fields) -> Result<Vec<PathBuf>, String> {
    let dirs: Vec<_> = words(fields, "hs-source-dirs").collect();
    if dirs.is_empty() {
        return Err("expected explicit Cabal hs-source-dirs".into());
    }
    dirs.into_iter()
        .map(|dir| {
            let full = checked_path(root, Path::new(dir))?;
            if !full.is_dir() {
                return Err(format!(
                    "Cabal source directory is not a directory: {}",
                    full.display()
                ));
            }
            Ok(full)
        })
        .collect()
}

fn source(root: &Path, dirs: &[PathBuf], path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!("invalid Cabal source path {}", path.display()));
    }
    let mut matches = dirs
        .iter()
        .map(|dir| dir.join(path))
        .filter(|candidate| candidate.exists());
    let name = matches
        .next()
        .ok_or_else(|| format!("missing Cabal source {}", path.display()))?;
    if matches.next().is_some() {
        return Err(format!("ambiguous Cabal source {}", path.display()));
    }
    let relative = name
        .strip_prefix(root)
        .map_err(|_| format!("source leaves Cabal root: {}", name.display()))?;
    let real = checked_path(root, relative)?;
    if !real.is_file() {
        return Err(format!("Cabal source is not a file: {}", real.display()));
    }
    Ok(real)
}

fn modules(
    root: &Path,
    dirs: &[PathBuf],
    names: impl Iterator<Item = impl AsRef<str>>,
) -> Result<Vec<PathBuf>, String> {
    names
        .map(|name| {
            let name = name.as_ref();
            if !name.split('.').all(|part| {
                part.starts_with(|c: char| c.is_ascii_uppercase())
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            }) {
                return Err(format!("unsupported Cabal module name {name}"));
            }
            source(
                root,
                dirs,
                Path::new(&format!("{}.hs", name.replace('.', "/"))),
            )
        })
        .collect()
}

pub(crate) fn inspect(
    manifest: &Path,
    suite: &str,
    ghc_version: &str,
) -> Result<Selection, String> {
    let manifest =
        fs::canonicalize(manifest).map_err(|error| format!("{}: {error}", manifest.display()))?;
    let root = manifest
        .parent()
        .ok_or("Cabal manifest has no parent directory")?;
    let text = fs::read_to_string(&manifest)
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    let mut rows = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.trim_start().starts_with("--") || line.is_empty() {
            continue;
        }
        if line.contains('\t') {
            return Err(format!(
                "line {}: tabs in Cabal stanza are outside the supported slice",
                index + 1
            ));
        }
        rows.push((index + 1, line));
    }
    let header_value = |key| {
        rows.iter()
            .take_while(|(_, line)| line.starts_with(' ') || field(line).is_some())
            .find_map(|(_, line)| {
                field(line).and_then(|(name, value)| (name == key).then_some(value))
            })
    };
    if header_value("build-type") != Some("Simple") {
        return Err("Cabal build-type must be explicitly Simple".into());
    }
    let package = header_value("name").ok_or("missing Cabal package name")?;
    let reference = version(ghc_version)?;
    let (suite_line, suite_rows) = section(&rows, &format!("test-suite {suite}"))?;
    let (_, library_rows) = section(&rows, "library")?;
    let test = fields(suite_rows, &reference)?;
    let library = fields(library_rows, &reference)?;
    if required(&test, "type")? != "exitcode-stdio-1.0" {
        return Err("only exitcode-stdio-1.0 Cabal test suites are supported".into());
    }
    let language = required(&test, "default-language")?;
    let library_language = required(&library, "default-language")?;
    if language != "Haskell2010" || library_language != "Haskell2010" {
        return Err("only the Haskell2010 Cabal slice is supported".into());
    }
    let ignored_warning_flags = words(&library, "ghc-options")
        .chain(words(&test, "ghc-options"))
        .map(|flag| match flag {
            "-Wall"
            | "-Wcompat"
            | "-Wnoncanonical-monad-instances"
            | "-Wno-trustworthy-safe"
            | "-Wnoncanonical-monadfail-instances" => Ok(flag.into()),
            _ => Err(format!("unsupported Cabal ghc-option {flag}")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let test_dependencies = dependency_specs(&test)?;
    if !test_dependencies
        .iter()
        .any(|dependency| dependency.split_whitespace().next() == Some(package))
    {
        return Err("selected Cabal test does not depend on the main library".into());
    }

    let test_dirs = source_dirs(root, &test)?;
    let library_dirs = source_dirs(root, &library)?;
    let entry = source(root, &test_dirs, Path::new(required(&test, "main-is")?))?;
    let mut test_sources = vec![entry.clone()];
    test_sources.extend(modules(root, &test_dirs, words(&test, "other-modules"))?);
    let library_sources = modules(
        root,
        &library_dirs,
        words(&library, "exposed-modules").chain(words(&library, "other-modules")),
    )?;
    if library_sources.is_empty() {
        return Err("Cabal library has no declared sources".into());
    }
    Ok(Selection {
        entry,
        test_sources,
        test_dependencies,
        library_sources,
        library_dependencies: dependency_specs(&library)?,
        language: language.into(),
        library_language: library_language.into(),
        test_extensions: words(&test, "default-extensions")
            .map(str::to_owned)
            .collect(),
        library_extensions: words(&library, "default-extensions")
            .map(str::to_owned)
            .collect(),
        test_other_extensions: words(&test, "other-extensions")
            .map(str::to_owned)
            .collect(),
        library_other_extensions: words(&library, "other-extensions")
            .map(str::to_owned)
            .collect(),
        ignored_warning_flags,
        provenance: format!("{}:{suite_line}", manifest.display()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STANZA: &str = include_str!("fixtures/cabal-parsec-issue127.cabal");

    #[test]
    fn root_adr0358_i1_a1_resolves_parsec_component() {
        let root = std::env::temp_dir().join(format!("mimoid-0358-cabal-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(root.join("src/Text")).unwrap();
        fs::create_dir(root.join("test")).unwrap();
        fs::write(root.join("src/Text/Parsec.hs"), "").unwrap();
        fs::write(root.join("test/issue127.hs"), "").unwrap();
        let manifest = root.join("parsec.cabal");
        fs::write(&manifest, STANZA).unwrap();
        let current = inspect(&manifest, "parsec-issue127", "9.14.1").unwrap();
        let old = inspect(&manifest, "parsec-issue127", "8.6.5").unwrap();
        assert!(current.entry.ends_with("test/issue127.hs"));
        assert_eq!(current.test_sources, [current.entry.clone()]);
        assert!(current.library_sources[0].ends_with("src/Text/Parsec.hs"));
        assert_eq!(current.test_dependencies, ["base", "parsec"]);
        assert_eq!(
            current.library_dependencies,
            ["base >=4.12.0.0 && <4.23", "bytestring >=0.10.8.2 && <0.13"]
        );
        assert_eq!(current.language, "Haskell2010");
        assert_eq!(current.library_language, "Haskell2010");
        assert_eq!(
            current.library_other_extensions,
            ["CPP", "DeriveDataTypeable"]
        );
        assert!(current.test_extensions.is_empty());
        assert!(current.library_extensions.is_empty());
        assert!(current.test_other_extensions.is_empty());
        assert_eq!(current.ignored_warning_flags, ["-Wall"]);
        assert_eq!(
            old.ignored_warning_flags,
            ["-Wall", "-Wnoncanonical-monadfail-instances"]
        );
        assert!(current.provenance.ends_with(":16"));

        fs::write(&manifest, STANZA.replace("-Wall", "-fplugin=Unknown")).unwrap();
        assert!(
            inspect(&manifest, "parsec-issue127", "9.14.1")
                .unwrap_err()
                .contains("unsupported Cabal ghc-option")
        );
        fs::write(
            &manifest,
            STANZA.replace("impl(ghc <8.8)", "flag(external)"),
        )
        .unwrap();
        assert!(
            inspect(&manifest, "parsec-issue127", "9.14.1")
                .unwrap_err()
                .contains("unsupported Cabal condition")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
