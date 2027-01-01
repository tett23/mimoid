//! Static inspection of the supported build-definition slices in ADR 0358.
//! Inspection produces discovered inputs and unresolved declarations, never a lock.

use std::{collections::BTreeSet, fs, path::Path};

type Records = Vec<(&'static str, String)>;

pub fn inspect(language: &str, definition: &Path, target: &str) -> Result<Records, String> {
    let text = fs::read_to_string(definition)
        .map_err(|error| format!("{}: {error}", definition.display()))?;
    let mut records = match language {
        "scala3" => scala(&text, target),
        "ocaml" => dune(&text, target),
        "fsharp" => fsharp(&text, target),
        "koka" => koka(definition, target),
        "idris2" => idris(&text, target),
        _ => Err(format!("unsupported build adapter: {language}")),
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
