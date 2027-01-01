//! Static inspection of the supported build-definition slices in ADR 0358.
//! Inspection produces discovered inputs and unresolved declarations, never a lock.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

type Records = Vec<(&'static str, String)>;

pub(crate) const SCALACHECK_REPOSITORY: &str = "typelevel/scalacheck";
pub(crate) const SCALACHECK_REVISION: &str = "0f4e6570eda0801b654f6bb55adf6ac9c1b86846";
const SCALACHECK_AUDITED_INPUTS: [(&str, &str); 6] = [
    (
        "build.sbt",
        "a439eec97cdb4ce74193582b641cfe12e61ec298e51d390bace40185c3a213ff",
    ),
    (
        ".github/workflows/ci.yml",
        "ebda4a84a86cf8bcd75236c25c6aef8abf2ae7e893d343826bf18c0ecaf4495e",
    ),
    (
        "project/build.properties",
        "ac2fd3084c04237403800632cb0d5da979bf0dfa9bf88a1b83eac7b50f08b6b2",
    ),
    (
        "project/plugin.sbt",
        "f6e64037ee5f1d921c83be2a399cd344d96fa9f8f419e4d3e83d181b2e5d16a4",
    ),
    (
        "project/codegen.scala",
        "40f5b5f55dbf60b3baa38ee9a9ec2fd9f6f3299136f3bbe2bbfe0a7f5e3d98e6",
    ),
    (
        "project/CustomHeaderPlugin.scala",
        "a4a7984e33f9eee4f792b3a9f8499beb29c91d29ab5a322f6146f469d3bdf51d",
    ),
];

pub fn inspect(language: &str, definition: &Path, target: &str) -> Result<Records, String> {
    let mut records = match (language, target) {
        ("scala3", "rootJVM") => scalacheck_jvm_root(definition),
        ("scala3", other) if other != "testsJVM" => Err(format!(
            "unsupported sbt entry {other}: supported entries are testsJVM and rootJVM"
        )),
        _ => {
            let text = fs::read_to_string(definition)
                .map_err(|error| format!("{}: {error}", definition.display()))?;
            match language {
                "scala3" => scala(&text, target),
                "ocaml" => dune(&text, target),
                "fsharp" => fsharp(&text, target),
                "koka" => koka(definition, target),
                "idris2" => idris(&text, target),
                _ => Err(format!("unsupported build adapter: {language}")),
            }
        }
    }?;
    records.insert(0, ("definition", definition.display().to_string()));
    if records
        .iter()
        .any(|(_, value)| value.chars().any(char::is_control))
    {
        return Err("build metadata contains a control character".into());
    }
    Ok(records)
}

fn canonical_root_from_definition(definition: &Path) -> Result<PathBuf, String> {
    if definition.file_name().and_then(|name| name.to_str()) != Some("build.sbt") {
        return Err(format!(
            "{}: rootJVM requires build.sbt",
            definition.display()
        ));
    }
    let parent = definition
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::canonicalize(parent).map_err(|error| format!("{}: {error}", parent.display()))
}

fn resolve_contained_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let candidate = root.join(relative);
    let real = fs::canonicalize(&candidate).map_err(|error| format!("{relative}: {error}"))?;
    if !real.starts_with(root) {
        return Err(format!("{relative}: path resolves outside source root"));
    }
    Ok(real)
}

fn resolve_contained_file(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let real = resolve_contained_path(root, relative)?;
    let meta = fs::symlink_metadata(&real).map_err(|error| format!("{relative}: {error}"))?;
    if !meta.file_type().is_file() {
        return Err(format!("{relative}: expected regular file"));
    }
    Ok(real)
}

fn verify_scalacheck_revision(root: &Path, expected_revision: &str) -> Result<(), String> {
    let marker = resolve_contained_file(root, ".fetched-rev")?;
    let revision =
        fs::read_to_string(&marker).map_err(|error| format!(".fetched-rev: {error}"))?;
    if revision.trim() != expected_revision {
        return Err(format!(
            ".fetched-rev: expected pinned revision {expected_revision}"
        ));
    }
    Ok(())
}

fn check_extra_root_inputs(root: &Path) -> Result<(), String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(root).map_err(|error| format!("{}: {error}", root.display()))? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "non-UTF-8 build input".to_owned())?;
        names.push(name);
    }
    names.sort();
    for name in names {
        if name != "build.sbt"
            && (name.ends_with(".sbt") || matches!(name.as_str(), ".jvmopts" | ".sbtopts"))
        {
            return Err(format!("{name}: unexpected build input"));
        }
    }
    Ok(())
}

fn check_extra_project_inputs(root: &Path) -> Result<(), String> {
    let project_dir = resolve_contained_path(root, "project")?;
    if !fs::symlink_metadata(&project_dir)
        .map_err(|error| format!("project: {error}"))?
        .file_type()
        .is_dir()
    {
        return Err("project: expected directory".into());
    }
    let allowed = [
        "build.properties",
        "plugin.sbt",
        "codegen.scala",
        "CustomHeaderPlugin.scala",
    ];
    let mut entries = Vec::new();
    for entry in fs::read_dir(&project_dir).map_err(|error| format!("project: {error}"))? {
        let entry = entry.map_err(|error| format!("project: {error}"))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "project: non-UTF-8 build input".to_owned())?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("project/{name}: {error}"))?;
        entries.push((name, file_type));
    }
    entries.sort_by(|(a, _), (b, _)| a.cmp(b));
    for (name, file_type) in entries {
        if allowed.contains(&name.as_str()) {
            continue;
        }
        // Unevaluated build cache directory is tracked separately from static build definitions.
        if name == "target" && file_type.is_dir() {
            continue;
        }
        return Err(format!("project/{name}: unexpected build input"));
    }
    Ok(())
}

fn scalacheck_records() -> Records {
    let mut records = Vec::with_capacity(28);
    for (path, digest) in SCALACHECK_AUDITED_INPUTS {
        records.push(("audited-input", format!("{path} sha256={digest}")));
    }
    records.extend([
        ("entry", "rootJVM / Test / test".into()),
        (
            "selection",
            "ubuntu-22.04 / Scala 3.3.9 / Temurin 8.0.514+1 / workers 1 or 4".into(),
        ),
        (
            "selection-origin",
            ".github/workflows/ci.yml:26-101; CI jobs 49312590722/151733881718 and 49312590722/151733881754; temurin8 jdk8u514-b01".into(),
        ),
        ("tool-version", "sbt 1.13.2".into()),
        ("tool-origin", "project/build.properties".into()),
        (
            "aggregate-dependency",
            "rootJVM / Test -> coreJVM / Test".into(),
        ),
        (
            "aggregate-dependency",
            "rootJVM / Test -> bench / Test".into(),
        ),
        (
            "project-dependency",
            "bench / Compile -> coreJVM / Compile".into(),
        ),
        (
            "aggregate-origin",
            "build.sbt:72,82,115-121; sbt-typelevel-ci 0.8.7 CrossRootProject.scala:101-118,136-142".into(),
        ),
        (
            "aggregate-plugin-source",
            "sbt-typelevel-ci_2.12_1.0-0.8.7-sources.jar sha256=60112be6e5b247bfbc5ee28945703bd07c6f01eb7008c04b6e49eb72f9e1c458".into(),
        ),
        (
            "generated-input",
            "coreJVM / Compile: project/codegen.scala".into(),
        ),
        (
            "generated-output",
            "coreJVM / Compile: org/scalacheck/ArbitraryArities.scala".into(),
        ),
        (
            "generated-output",
            "coreJVM / Compile: org/scalacheck/GenArities.scala".into(),
        ),
        (
            "generated-output",
            "coreJVM / Compile: org/scalacheck/CogenArities.scala".into(),
        ),
        ("external-declarations-origin", "build.sbt".into()),
        ("source-layout-origin", "build.sbt".into()),
        (
            "test-process",
            "coreJVM / Test forks a child JVM (build.sbt:97)".into(),
        ),
        (
            "unresolved-setting",
            "effective sbt classpath and conflict resolution / evictions".into(),
        ),
        (
            "unresolved-setting",
            "generated source contents for ArbitraryArities.scala, GenArities.scala, CogenArities.scala".into(),
        ),
        (
            "unresolved-setting",
            "guest JDK artifact placement and verification (Temurin 8.0.514+1 / jdk8u514-b01)".into(),
        ),
        (
            "unresolved-setting",
            "unevaluated build cache (excluded from static build-definition matching)".into(),
        ),
        (
            "execution",
            "not-run; complete closure, isolated guest, and child JVM approvals required".into(),
        ),
    ]);
    records
}

fn scalacheck_jvm_root_with_pins(
    definition: &Path,
    expected_revision: &str,
    audited_inputs: &[(&str, &str)],
) -> Result<Records, String> {
    let root = canonical_root_from_definition(definition)?;
    verify_scalacheck_revision(&root, expected_revision)?;
    resolve_contained_file(&root, "build.sbt")?;
    check_extra_root_inputs(&root)?;
    check_extra_project_inputs(&root)?;
    for &(relative, expected_sha256) in audited_inputs {
        let real = resolve_contained_file(&root, relative)?;
        let actual = crate::graph::sha256(&real)?;
        if !actual.eq_ignore_ascii_case(expected_sha256) {
            return Err(format!("{relative}: SHA-256 mismatch"));
        }
    }
    Ok(scalacheck_records())
}

/// Static profile for the pinned `typelevel/scalacheck` `rootJVM` entry (root ADR 0460).
/// Verification checks canonical containment before reading any file or enumerating `project/`.
fn scalacheck_jvm_root(definition: &Path) -> Result<Records, String> {
    scalacheck_jvm_root_with_pins(definition, SCALACHECK_REVISION, &SCALACHECK_AUDITED_INPUTS)
}

fn scala(text: &str, target: &str) -> Result<Records, String> {
    if target != "testsJVM" {
        return Err("supported sbt entry is testsJVM".into());
    }
    let mut records = vec![("entry", "testsJVM / Test".into())];
    for name in ["tests", "testkit"] {
        let head = format!("lazy val {name} = crossProject(");
        let stanza = text.lines().skip_while(|line| !line.starts_with(&head));
        let mut stanza = stanza.peekable();
        if !stanza
            .peek()
            .is_some_and(|line| line.contains("JVMPlatform"))
        {
            return Err(format!("missing JVM crossProject definition for {name}"));
        }
        for line in stanza.take_while(|line| !line.trim().is_empty()).skip(1) {
            let line = line.trim();
            if let Some(args) = line
                .strip_prefix(".dependsOn(")
                .and_then(|s| s.strip_suffix(')'))
            {
                for dependency in args.split(',').map(str::trim) {
                    records.push(("project-dependency", format!("{name}: {dependency}")));
                }
            } else if line.contains("buildInfo") || line.contains("BuildInfoPlugin") {
                records.push(("generated-input", format!("{name}: {line}")));
            } else if line.contains("Dependencies") || line.contains("Settings") {
                records.push(("unresolved-setting", format!("{name}: {line}")));
            }
        }
    }
    Ok(records)
}

fn dune(text: &str, target: &str) -> Result<Records, String> {
    if target != "release" {
        return Err("supported Dune profile is release".into());
    }
    let mut tokens = Vec::new();
    for line in text
        .lines()
        .map(|line| line.split(';').next().unwrap_or_default())
    {
        let separated = line.replace('(', " ( ").replace(')', " ) ");
        tokens.extend(separated.split_whitespace().map(str::to_owned));
    }
    let mut depth = 0usize;
    let mut start = 0;
    let mut fields = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        match token.as_str() {
            "(" => {
                if depth == 1 {
                    start = index + 1;
                }
                depth += 1;
            }
            ")" => {
                depth = depth.checked_sub(1).ok_or("unbalanced Dune stanza")?;
                if depth == 1 {
                    fields.push(&tokens[start..index]);
                }
            }
            _ => (),
        }
    }
    if depth != 0
        || !tokens.get(1).is_some_and(|word| word == "test")
        || tokens.iter().filter(|word| word.as_str() == "test").count() != 1
    {
        return Err("expected one Dune test stanza".into());
    }
    let mut records = vec![("profile", target.into())];
    for field in fields {
        let Some((key, values)) = field.split_first() else {
            return Err("empty Dune field".into());
        };
        match key.as_str() {
            "name" if values.len() == 1 => records.push(("entry", values[0].clone())),
            "libraries" if !values.iter().any(|v| v == "(" || v == ")") => {
                records.extend(values.iter().cloned().map(|value| ("library", value)));
            }
            "flags" => records.push(("flags", values.join(" "))),
            "preprocess" => records.push(("preprocess", values.join(" "))),
            "package" | "modes" => (),
            _ => return Err(format!("unsupported Dune test field: {key}")),
        }
    }
    if !records.iter().any(|(kind, _)| *kind == "entry") {
        return Err("Dune test has no name".into());
    }
    Ok(records)
}

fn tag_value<'a>(line: &'a str, tag: &str) -> Option<&'a str> {
    line.strip_prefix(&format!("<{tag}>"))?
        .strip_suffix(&format!("</{tag}>"))
}

fn fsharp(text: &str, target: &str) -> Result<Records, String> {
    let mut records = Vec::new();
    let mut matching_framework = false;
    for line in text.lines().map(str::trim) {
        if let Some(frameworks) =
            tag_value(line, "TargetFrameworks").or_else(|| tag_value(line, "TargetFramework"))
        {
            matching_framework |= frameworks.split(';').any(|framework| framework == target);
        }
        for (tag, kind) in [
            ("Compile", "source"),
            ("ProjectReference", "project-reference"),
            ("PackageReference", "unresolved-package"),
        ] {
            let Some(value) = line.strip_prefix(&format!("<{tag} Include=\"")) else {
                continue;
            };
            let (path, tail) = value
                .split_once('"')
                .ok_or("unterminated MSBuild Include")?;
            if path.contains(['$', '*', '?', '&']) {
                return Err(format!("unsupported MSBuild Include: {path}"));
            }
            let tail = tail.trim();
            if !matches!(
                tail,
                "/>" | "Condition=\"'$(FABLE_COMPILER)' != 'true'\" />"
            ) {
                return Err(format!("unsupported MSBuild {tag} metadata: {tail}"));
            }
            records.push((kind, path.into()));
        }
        if line.starts_with("<Import ")
            || line.starts_with("<Choose>")
            || line.contains("Group Condition=")
        {
            return Err(format!("unsupported MSBuild condition or import: {line}"));
        }
    }
    if !matching_framework || !records.iter().any(|(kind, _)| *kind == "source") {
        return Err("requested framework not declared or no ordered Compile items".into());
    }
    records.insert(0, ("framework", target.into()));
    Ok(records)
}

fn koka(definition: &Path, target: &str) -> Result<Records, String> {
    if target.is_empty() {
        return Err("an explicit Koka entry is required".into());
    }
    let entry = fs::canonicalize(definition).map_err(|error| error.to_string())?;
    let directory = entry.parent().ok_or("Koka entry has no parent")?;
    let root = directory
        .ancestors()
        .find(|path| path.join(".fetched-rev").is_file() || path.join(".git").exists())
        .unwrap_or(directory);
    let mut records = vec![("entry", target.into())];
    let mut work = vec![entry.clone()];
    let mut seen = BTreeSet::new();
    while let Some(path) = work.pop() {
        if !path.starts_with(root) || !seen.insert(path.clone()) {
            continue;
        }
        let text =
            fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        records.push(("source", path.display().to_string()));
        let mut dependencies = Vec::new();
        for line in text.lines().map(str::trim) {
            let declaration = line.strip_prefix("pub ").unwrap_or(line);
            let Some(declaration) = declaration.strip_prefix("import ") else {
                continue;
            };
            let Some(name) = declaration.split_whitespace().next() else {
                continue;
            };
            let name = declaration
                .split_once('=')
                .map_or(name, |(_, rhs)| rhs.trim());
            if !name.split('/').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || b"_-".contains(&ch))
            }) {
                records.push(("unsupported-import", declaration.into()));
                continue;
            }
            let relative = format!("{name}.kk");
            let input = [path.parent().unwrap_or(root), directory, root]
                .into_iter()
                .filter_map(|base| fs::canonicalize(base.join(&relative)).ok())
                .find(|candidate| candidate.is_file() && candidate.starts_with(root));
            if let Some(input) = input {
                dependencies.push(input);
            } else {
                records.push(("unresolved-import", name.into()));
            }
        }
        work.extend(dependencies.into_iter().rev());
    }
    let read_local = |name| {
        let path = fs::canonicalize(root.join(name)).ok()?;
        path.starts_with(root)
            .then(|| fs::read_to_string(path).ok())
            .flatten()
    };
    if let Some(submodules) = read_local(".gitmodules") {
        for line in submodules.lines().map(str::trim) {
            if let Some(path) = line.strip_prefix("path = ") {
                records.push(("unresolved-gitlink", path.into()));
            }
        }
    }
    if let Some(generator) = read_local("alex.sh") {
        for line in generator
            .lines()
            .filter(|line| line.starts_with("stack run alex "))
        {
            records.push(("generator-declaration", line.into()));
        }
    }
    Ok(records)
}

fn idris(text: &str, target: &str) -> Result<Records, String> {
    if target != "native" {
        return Err("supported Idris package target is native".into());
    }
    let mut records = Vec::new();
    let mut active = "";
    for line in text.lines() {
        let line = line.split("--").next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix("package ") {
            records.push(("package", name.into()));
            continue;
        }
        let value = if let Some((key, value)) = line.split_once('=') {
            active = key.trim();
            value.trim()
        } else {
            line
        };
        let kind = match active {
            "sourcedir" => "source-directory",
            "modules" => "module",
            "depends" => "dependency",
            "main" => "main",
            "executable" => "executable",
            "authors" | "version" | "brief" | "readme" | "license" | "homepage" | "maintainers" => {
                continue;
            }
            _ => return Err(format!("unsupported Idris package field: {active}")),
        };
        records.extend(
            value
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| (kind, v.trim_matches('"').to_owned())),
        );
    }
    if !records
        .iter()
        .any(|(kind, _)| matches!(*kind, "module" | "main"))
    {
        return Err("Idris package declares no modules or main".into());
    }
    if !records.iter().any(|(kind, _)| *kind == "executable") {
        records.push(("package-entry", "library-only-declaration".into()));
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static UNIQUE: AtomicUsize = AtomicUsize::new(0);

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "mimoid-0460-{label}-{}-{}",
                std::process::id(),
                UNIQUE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn write(&self, relative: &str, text: &str) -> PathBuf {
            let path = self.0.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_synthetic_scalacheck(dir: &Scratch) -> (PathBuf, Vec<(&'static str, String)>) {
        let files = [
            ("build.sbt", "lazy val root = project.aggregate(core, bench)\n"),
            (".github/workflows/ci.yml", "name: CI\n"),
            ("project/build.properties", "sbt.version=1.13.2\n"),
            ("project/plugin.sbt", "// sbt-typelevel 0.8.7\n"),
            ("project/codegen.scala", "// codegen\n"),
            ("project/CustomHeaderPlugin.scala", "// header\n"),
        ];
        dir.write(".fetched-rev", &format!("{SCALACHECK_REVISION}\n"));
        let mut pins = Vec::with_capacity(files.len());
        for (relative, body) in files {
            let path = dir.write(relative, body);
            let digest = crate::graph::sha256(&path).unwrap();
            pins.push((relative, digest));
        }
        (dir.0.join("build.sbt"), pins)
    }

    #[test]
    fn root_adr0460_a1_discovers_pinned_scalacheck_root() {
        assert_eq!(
            SCALACHECK_REVISION,
            "0f4e6570eda0801b654f6bb55adf6ac9c1b86846"
        );
        assert_eq!(
            SCALACHECK_AUDITED_INPUTS,
            [
                (
                    "build.sbt",
                    "a439eec97cdb4ce74193582b641cfe12e61ec298e51d390bace40185c3a213ff",
                ),
                (
                    ".github/workflows/ci.yml",
                    "ebda4a84a86cf8bcd75236c25c6aef8abf2ae7e893d343826bf18c0ecaf4495e",
                ),
                (
                    "project/build.properties",
                    "ac2fd3084c04237403800632cb0d5da979bf0dfa9bf88a1b83eac7b50f08b6b2",
                ),
                (
                    "project/plugin.sbt",
                    "f6e64037ee5f1d921c83be2a399cd344d96fa9f8f419e4d3e83d181b2e5d16a4",
                ),
                (
                    "project/codegen.scala",
                    "40f5b5f55dbf60b3baa38ee9a9ec2fd9f6f3299136f3bbe2bbfe0a7f5e3d98e6",
                ),
                (
                    "project/CustomHeaderPlugin.scala",
                    "a4a7984e33f9eee4f792b3a9f8499beb29c91d29ab5a322f6146f469d3bdf51d",
                ),
            ]
        );

        let dir = Scratch::new("a1");
        let (definition, pins) = write_synthetic_scalacheck(&dir);
        let borrowed: Vec<(&str, &str)> = pins.iter().map(|(k, v)| (*k, v.as_str())).collect();

        let first =
            scalacheck_jvm_root_with_pins(&definition, SCALACHECK_REVISION, &borrowed).unwrap();
        let second =
            scalacheck_jvm_root_with_pins(&definition, SCALACHECK_REVISION, &borrowed).unwrap();
        assert_eq!(first, second);

        // An unevaluated project/target build cache directory does not alter static metadata.
        fs::create_dir(dir.0.join("project/target")).unwrap();
        let with_cache =
            scalacheck_jvm_root_with_pins(&definition, SCALACHECK_REVISION, &borrowed).unwrap();
        assert_eq!(first, with_cache);

        assert!(first.contains(&("entry", "rootJVM / Test / test".into())));
        assert_eq!(
            first
                .iter()
                .filter(|(kind, _)| *kind == "aggregate-dependency")
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>(),
            [
                "rootJVM / Test -> coreJVM / Test",
                "rootJVM / Test -> bench / Test",
            ]
        );
        assert!(first.contains(&(
            "project-dependency",
            "bench / Compile -> coreJVM / Compile".into()
        )));
        assert!(first.iter().any(|(kind, value)| {
            *kind == "aggregate-plugin-source"
                && value.contains("sbt-typelevel-ci_2.12_1.0-0.8.7-sources.jar")
                && value.contains("60112be6e5b247bfbc5ee28945703bd07c6f01eb7008c04b6e49eb72f9e1c458")
        }));
        assert!(first.contains(&(
            "generated-input",
            "coreJVM / Compile: project/codegen.scala".into()
        )));
        assert_eq!(
            first
                .iter()
                .filter(|(kind, _)| *kind == "generated-output")
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>(),
            [
                "coreJVM / Compile: org/scalacheck/ArbitraryArities.scala",
                "coreJVM / Compile: org/scalacheck/GenArities.scala",
                "coreJVM / Compile: org/scalacheck/CogenArities.scala",
            ]
        );
        assert!(
            first
                .iter()
                .any(|(kind, value)| *kind == "test-process" && value.contains("forks a child JVM"))
        );
        assert!(
            first
                .iter()
                .filter(|(kind, _)| *kind == "unresolved-setting")
                .count()
                >= 3
        );
        assert!(
            first
                .iter()
                .any(|(kind, value)| *kind == "execution" && value.starts_with("not-run;"))
        );

        // The real entry point must enforce the hardcoded ADR 0460 digests, rejecting synthetic bytes.
        let error = inspect("scala3", &definition, "rootJVM").unwrap_err();
        assert!(error.contains("SHA-256 mismatch"), "{error}");
    }

    #[test]
    fn root_adr0460_a2_rejects_changed_or_external_build_input() {
        let check = |name: &str,
                     mutate: &dyn Fn(&Scratch, &Scratch),
                     expected: &str,
                     via_inspect: bool,
                     target: &str| {
            let dir = Scratch::new(&format!("a2-{name}"));
            let outside = Scratch::new(&format!("a2-{name}-out"));
            let (definition, pins) = write_synthetic_scalacheck(&dir);
            let borrowed: Vec<(&str, &str)> = pins.iter().map(|(k, v)| (*k, v.as_str())).collect();
            mutate(&dir, &outside);
            let result = if via_inspect {
                inspect("scala3", &definition, target)
            } else {
                scalacheck_jvm_root_with_pins(&definition, SCALACHECK_REVISION, &borrowed)
            };
            let error = result.expect_err(&format!("expected rejection for case {name}"));
            assert!(
                error.contains(expected),
                "case {name}: expected {expected:?}, got {error:?}"
            );
            assert!(
                !error.contains("rootJVM / Test / test")
                    && !error.contains("aggregate-dependency")
                    && !error.contains("generated-output"),
                "case {name}: static metadata leaked in error: {error:?}"
            );
        };

        // Missing inputs and wrong filename.
        check(
            "missing-rev",
            &|d, _| fs::remove_file(d.0.join(".fetched-rev")).unwrap(),
            ".fetched-rev",
            false,
            "rootJVM",
        );
        check(
            "missing-build-sbt",
            &|d, _| fs::remove_file(d.0.join("build.sbt")).unwrap(),
            "build.sbt",
            false,
            "rootJVM",
        );
        check(
            "missing-plugin-sbt",
            &|d, _| fs::remove_file(d.0.join("project/plugin.sbt")).unwrap(),
            "project/plugin.sbt",
            false,
            "rootJVM",
        );
        check(
            "missing-ci-yml",
            &|d, _| fs::remove_file(d.0.join(".github/workflows/ci.yml")).unwrap(),
            ".github/workflows/ci.yml",
            false,
            "rootJVM",
        );
        check(
            "missing-project-dir",
            &|d, _| fs::remove_dir_all(d.0.join("project")).unwrap(),
            "project",
            false,
            "rootJVM",
        );
        {
            let dir = Scratch::new("a2-wrong-filename");
            let custom = dir.write("custom.sbt", "// not build.sbt\n");
            let error = inspect("scala3", &custom, "rootJVM").unwrap_err();
            assert!(
                error.contains("custom.sbt") && error.contains("build.sbt"),
                "{error}"
            );
        }

        // Changed content / SHA-256 mismatch.
        check(
            "changed-build-sbt",
            &|d, _| {
                d.write("build.sbt", "lazy val root = project.aggregate(core)\n");
            },
            "build.sbt: SHA-256 mismatch",
            false,
            "rootJVM",
        );
        check(
            "changed-ci-yml",
            &|d, _| {
                d.write(".github/workflows/ci.yml", "name: changed\n");
            },
            ".github/workflows/ci.yml: SHA-256 mismatch",
            false,
            "rootJVM",
        );
        check(
            "changed-build-properties",
            &|d, _| {
                d.write("project/build.properties", "sbt.version=1.13.3\n");
            },
            "project/build.properties: SHA-256 mismatch",
            false,
            "rootJVM",
        );
        check(
            "changed-codegen",
            &|d, _| {
                d.write("project/codegen.scala", "// altered\n");
            },
            "project/codegen.scala: SHA-256 mismatch",
            false,
            "rootJVM",
        );

        // Wrong revision.
        check(
            "wrong-revision",
            &|d, _| {
                d.write(".fetched-rev", "1111111111111111111111111111111111111111\n");
            },
            ".fetched-rev: expected pinned revision",
            false,
            "rootJVM",
        );

        // Extra build inputs in root and project/.
        check(
            "extra-root-sbt",
            &|d, _| {
                d.write("custom.sbt", "");
            },
            "custom.sbt: unexpected build input",
            false,
            "rootJVM",
        );
        check(
            "extra-jvmopts",
            &|d, _| {
                d.write(".jvmopts", "-Xmx1G\n");
            },
            ".jvmopts: unexpected build input",
            false,
            "rootJVM",
        );
        check(
            "extra-sbtopts",
            &|d, _| {
                d.write(".sbtopts", "-no-colors\n");
            },
            ".sbtopts: unexpected build input",
            false,
            "rootJVM",
        );
        check(
            "extra-project-sbt",
            &|d, _| {
                d.write("project/custom.sbt", "");
            },
            "project/custom.sbt: unexpected build input",
            false,
            "rootJVM",
        );
        check(
            "extra-project-hidden-sbt",
            &|d, _| {
                d.write("project/.custom.sbt", "");
            },
            "project/.custom.sbt: unexpected build input",
            false,
            "rootJVM",
        );
        check(
            "extra-project-scala",
            &|d, _| {
                d.write("project/Extra.scala", "object Extra\n");
            },
            "project/Extra.scala: unexpected build input",
            false,
            "rootJVM",
        );
        check(
            "nested-meta-build",
            &|d, _| {
                fs::create_dir(d.0.join("project/project")).unwrap();
            },
            "project/project: unexpected build input",
            false,
            "rootJVM",
        );
        check(
            "project-target-file",
            &|d, _| {
                d.write("project/target", "not a dir");
            },
            "project/target: unexpected build input",
            false,
            "rootJVM",
        );

        // Non-JVM platforms via inspect().
        check(
            "platform-rootJS",
            &|_, _| {},
            "unsupported sbt entry rootJS",
            true,
            "rootJS",
        );
        check(
            "platform-rootNative",
            &|_, _| {},
            "unsupported sbt entry rootNative",
            true,
            "rootNative",
        );

        // Symlinks escaping source root (must fail BEFORE reading or enumerating).
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            check(
                "symlink-build-sbt-outside",
                &|d, out| {
                    let ext = out.write("build.sbt", "different content outside root\n");
                    fs::remove_file(d.0.join("build.sbt")).unwrap();
                    symlink(ext, d.0.join("build.sbt")).unwrap();
                },
                "build.sbt: path resolves outside source root",
                true,
                "rootJVM",
            );
            check(
                "symlink-fetched-rev-outside",
                &|d, out| {
                    let ext = out.write(".fetched-rev", "1111111111111111111111111111111111111111\n");
                    fs::remove_file(d.0.join(".fetched-rev")).unwrap();
                    symlink(ext, d.0.join(".fetched-rev")).unwrap();
                },
                ".fetched-rev: path resolves outside source root",
                false,
                "rootJVM",
            );
            check(
                "symlink-project-dir-outside",
                &|d, out| {
                    let ext_project = out.0.join("project");
                    fs::create_dir(&ext_project).unwrap();
                    out.write("project/extra.sbt", "");
                    fs::remove_dir_all(d.0.join("project")).unwrap();
                    symlink(ext_project, d.0.join("project")).unwrap();
                },
                "project: path resolves outside source root",
                false,
                "rootJVM",
            );
            check(
                "symlink-plugin-sbt-outside",
                &|d, out| {
                    let ext = out.write("plugin.sbt", "different outside\n");
                    fs::remove_file(d.0.join("project/plugin.sbt")).unwrap();
                    symlink(ext, d.0.join("project/plugin.sbt")).unwrap();
                },
                "project/plugin.sbt: path resolves outside source root",
                false,
                "rootJVM",
            );
            check(
                "symlink-github-dir-outside",
                &|d, out| {
                    let ext_gh = out.0.join(".github");
                    fs::create_dir_all(ext_gh.join("workflows")).unwrap();
                    out.write(".github/workflows/ci.yml", "outside\n");
                    fs::remove_dir_all(d.0.join(".github")).unwrap();
                    symlink(ext_gh, d.0.join(".github")).unwrap();
                },
                ".github/workflows/ci.yml: path resolves outside source root",
                false,
                "rootJVM",
            );
            check(
                "symlink-project-target-outside",
                &|d, out| {
                    let ext_target = out.0.join("target");
                    fs::create_dir(&ext_target).unwrap();
                    symlink(ext_target, d.0.join("project/target")).unwrap();
                },
                "project/target: unexpected build input",
                false,
                "rootJVM",
            );
        }
    }

    #[test]
    fn root_adr0358_sbt_selects_jvm_test_dependencies() {
        let input = "lazy val tests = crossProject(JSPlatform, JVMPlatform)\n  .dependsOn(testkit % Test)\n\nlazy val testkit = crossProject(JVMPlatform)\n  .dependsOn(core, laws)\n  .enablePlugins(BuildInfoPlugin)\n";
        let records = scala(input, "testsJVM").unwrap();
        assert!(records.contains(&("project-dependency", "tests: testkit % Test".into())));
        assert!(records.contains(&("project-dependency", "testkit: laws".into())));
        assert!(scala(input, "testsJS").is_err());
    }

    #[test]
    fn root_adr0358_dune_keeps_test_preprocessing() {
        let records = dune(
            "(test (name t) (libraries threads containers) (preprocess (action (run cpp %{input-file}))))",
            "release",
        ).unwrap();
        assert!(records.contains(&("entry", "t".into())));
        assert!(
            records
                .iter()
                .any(|(kind, value)| *kind == "preprocess" && value.contains("cpp"))
        );
        assert!(dune("(test (name t) (enabled_if true))", "release").is_err());
    }

    #[test]
    fn root_adr0358_msbuild_keeps_compile_order() {
        let records = fsharp(
            "<TargetFrameworks>net10.0;net11.0</TargetFrameworks>\n<Compile Include=\"Z.fs\" />\n<Compile Include=\"A.fs\" />\n",
            "net10.0",
        ).unwrap();
        assert_eq!(
            records,
            [
                ("framework", "net10.0".into()),
                ("source", "Z.fs".into()),
                ("source", "A.fs".into())
            ]
        );
        assert!(fsharp("<Import Project=\"custom.targets\" />", "net10.0").is_err());
    }

    #[test]
    fn root_adr0358_ipkg_distinguishes_library_from_executable() {
        let records = idris("package sop\nsourcedir = \"src\"\nmodules = Data.SOP\ndepends = base >= 0.6.0\n , elab-util\n", "native").unwrap();
        assert!(records.contains(&("dependency", "elab-util".into())));
        assert!(records.contains(&("package-entry", "library-only-declaration".into())));
        assert!(idris("package p\nprebuild = shell\n", "native").is_err());
    }

    #[test]
    fn root_adr0358_koka_resolves_local_import_and_reports_missing_module() {
        let directory =
            std::env::temp_dir().join(format!("mimoid-koka-adapter-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let entry = directory.join("main.kk");
        fs::write(&entry, "import local\n").unwrap();
        fs::write(directory.join("local.kk"), "import missing\n").unwrap();
        let result = koka(&entry, "main");
        fs::remove_dir_all(&directory).unwrap();
        let records = result.unwrap();
        assert_eq!(
            records.iter().filter(|(kind, _)| *kind == "source").count(),
            2
        );
        assert!(records.contains(&("unresolved-import", "missing".into())));
    }
}
