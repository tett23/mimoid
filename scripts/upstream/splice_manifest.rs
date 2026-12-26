//! Admit pre-prepared Template Haskell sources against a maintainer-pinned plan.
//! This module neither expands splices nor evaluates anything in the manifest.
//!
//! The preparation manifest and the separately supplied plan use the same
//! versioned TSV shape. The plan is trusted input to this verifier and pins the
//! accepted scope. The manifest carries the preparation stage's claimed scope.
//!
//! Required records are `version 1`, `package NAME`, `revision REV`,
//! `ghc VERSION`, `dependency-graph SHA256` and one or more
//! `module NAME ORIGINAL ORIGINAL_SHA256 EXPANDED EXPANDED_SHA256`.
//! `extension VALUE` and `cpp VALUE` retain order. Each separator is one tab.
//! Module paths are relative to their respective source roots.

use crate::graph::is_sha256;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug)]
pub(crate) struct VerifiedExpansion {
    pub(crate) module: String,
    pub(crate) original: PathBuf,
    pub(crate) expanded: PathBuf,
    /// Consumers should use these verified contents, without reopening `expanded`.
    pub(crate) text: String,
}

#[derive(Debug, PartialEq, Eq)]
struct ModulePin {
    original: PathBuf,
    original_sha256: String,
    expanded: PathBuf,
    expanded_sha256: String,
}

#[derive(Debug, Default)]
struct Manifest {
    package: Option<String>,
    revision: Option<String>,
    ghc: Option<String>,
    dependency_graph: Option<String>,
    extensions: Vec<String>,
    cpp: Vec<String>,
    modules: BTreeMap<String, ModulePin>,
    module_order: Vec<String>,
}

fn valid_module_name(module: &str) -> bool {
    module.split('.').all(|part| {
        part.starts_with(char::is_uppercase)
            && part
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '\'')
    })
}

fn relative_path(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!(
            "expected a relative splice path within its input root: {}",
            path.display()
        ));
    }
    Ok(())
}

fn parse(bytes: &[u8], label: &str) -> Result<Manifest, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{label} is not UTF-8"))?;
    let mut rows = text.lines().enumerate();
    if rows.next().map(|(_, line)| line) != Some("version\t1") {
        return Err(format!("{label}: expected splice manifest version 1"));
    }

    let mut manifest = Manifest::default();
    for (line_no, line) in rows {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let invalid = || format!("{label}:{}: invalid splice manifest record", line_no + 1);
        let fields: Vec<_> = line.split('\t').collect();
        if fields
            .iter()
            .any(|field| field.is_empty() || field.chars().any(char::is_control))
        {
            return Err(invalid());
        }
        match fields.as_slice() {
            ["package", value] if manifest.package.is_none() => {
                manifest.package = Some((*value).into());
            }
            ["revision", value]
                if manifest.revision.is_none()
                    && matches!(value.len(), 40 | 64)
                    && value.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                manifest.revision = Some(value.to_ascii_lowercase());
            }
            ["ghc", value] if manifest.ghc.is_none() => {
                manifest.ghc = Some((*value).into());
            }
            ["dependency-graph", value]
                if manifest.dependency_graph.is_none() && is_sha256(value) =>
            {
                manifest.dependency_graph = Some(value.to_ascii_lowercase());
            }
            ["extension", value] => manifest.extensions.push((*value).into()),
            ["cpp", value] => manifest.cpp.push((*value).into()),
            [
                "module",
                name,
                original,
                original_sha,
                expanded,
                expanded_sha,
            ] if valid_module_name(name) && is_sha256(original_sha) && is_sha256(expanded_sha) => {
                let original = PathBuf::from(original);
                let expanded = PathBuf::from(expanded);
                relative_path(&original)?;
                relative_path(&expanded)?;
                if !matches!(
                    original.extension().and_then(|s| s.to_str()),
                    Some("hs" | "lhs")
                ) || expanded.extension().and_then(|s| s.to_str()) != Some("hs")
                {
                    return Err(format!("{label}: splice paths must name Haskell sources"));
                }
                let pin = ModulePin {
                    original,
                    original_sha256: original_sha.to_ascii_lowercase(),
                    expanded,
                    expanded_sha256: expanded_sha.to_ascii_lowercase(),
                };
                if manifest.modules.insert((*name).into(), pin).is_some() {
                    return Err(format!("{label}: duplicate module {name}"));
                }
                manifest.module_order.push((*name).into());
            }
            _ => return Err(invalid()),
        }
    }
    if manifest.package.is_none()
        || manifest.revision.is_none()
        || manifest.ghc.is_none()
        || manifest.dependency_graph.is_none()
        || manifest.modules.is_empty()
    {
        return Err(format!("{label}: incomplete splice manifest"));
    }
    Ok(manifest)
}

fn verify_scope(expected: &Manifest, manifest: &Manifest) -> Result<(), String> {
    for (label, matches) in [
        ("package", expected.package == manifest.package),
        ("revision", expected.revision == manifest.revision),
        ("GHC version", expected.ghc == manifest.ghc),
        (
            "dependency graph",
            expected.dependency_graph == manifest.dependency_graph,
        ),
        ("extensions", expected.extensions == manifest.extensions),
        ("CPP settings", expected.cpp == manifest.cpp),
        (
            "module set",
            expected.modules.keys().eq(manifest.modules.keys()),
        ),
    ] {
        if !matches {
            return Err(format!("splice {label} does not match the maintainer plan"));
        }
    }
    for (name, pin) in &expected.modules {
        if manifest.modules.get(name) != Some(pin) {
            return Err(format!(
                "splice input or output pin for {name} does not match the maintainer plan"
            ));
        }
    }
    Ok(())
}

fn canonical_dir(path: &Path) -> Result<PathBuf, String> {
    let root = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !root.is_dir() {
        return Err(format!(
            "splice input root is not a directory: {}",
            root.display()
        ));
    }
    Ok(root)
}

fn scoped_file(root: &Path, path: &Path) -> Result<PathBuf, String> {
    relative_path(path)?;
    let mut current = root.to_path_buf();
    for part in path.components() {
        current.push(part);
        let metadata =
            fs::symlink_metadata(&current).map_err(|e| format!("{}: {e}", current.display()))?;
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "symbolic link in splice input path: {}",
                current.display()
            ));
        }
    }
    let actual = fs::canonicalize(&current).map_err(|e| format!("{}: {e}", current.display()))?;
    if !actual.starts_with(root) {
        return Err(format!(
            "splice input escapes its root: {}",
            current.display()
        ));
    }
    Ok(actual)
}

fn read_regular(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!(
            "splice input is not a regular file: {}",
            path.display()
        ));
    }
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !file
        .metadata()
        .map_err(|e| format!("{}: {e}", path.display()))?
        .is_file()
    {
        return Err(format!(
            "splice input is not a regular file: {}",
            path.display()
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(bytes)
}

pub(crate) fn sha256(bytes: &[u8]) -> Result<String, String> {
    // Hash the exact bytes that will be parsed or returned. Passing a file path
    // to a separate verifier could otherwise hash a different file version.
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("/usr/bin/shasum");
        command.args(["-a", "256"]);
        command
    };
    #[cfg(not(target_os = "macos"))]
    let mut command = Command::new("/usr/bin/sha256sum");
    let mut child = command
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start fixed SHA-256 utility: {e}"))?;
    let write = child.stdin.take().expect("stdin is piped").write_all(bytes);
    let output = child
        .wait_with_output()
        .map_err(|e| format!("cannot read SHA-256 result: {e}"))?;
    write.map_err(|e| format!("cannot submit data to SHA-256 utility: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    match stdout.split_ascii_whitespace().next() {
        Some(digest) if output.status.success() && is_sha256(digest) => {
            Ok(digest.to_ascii_lowercase())
        }
        _ => Err("fixed SHA-256 utility did not return a valid digest".into()),
    }
}

fn verify_bytes(bytes: &[u8], expected: &str, label: &str) -> Result<(), String> {
    if !is_sha256(expected) || !sha256(bytes)?.eq_ignore_ascii_case(expected) {
        return Err(format!("{label}: SHA-256 mismatch"));
    }
    Ok(())
}

/// Verify a pre-prepared manifest against a digest and selection supplied by a
/// trusted host. The maintainer plan lives outside the source and output roots.
/// Returned text is the same byte sequence whose SHA-256 was checked.
pub(crate) fn verify_approved(
    manifest: &Path,
    original_root: &Path,
    expanded_root: &Path,
    expected_plan: &Path,
    manifest_sha256: &str,
) -> Result<Vec<VerifiedExpansion>, String> {
    let original = canonical_dir(original_root)?;
    let expanded = canonical_dir(expanded_root)?;
    if original.starts_with(&expanded) {
        return Err("original splice root overlaps the prepared output directory".into());
    }

    let plan_path =
        fs::canonicalize(expected_plan).map_err(|e| format!("{}: {e}", expected_plan.display()))?;
    if plan_path.starts_with(&original) || plan_path.starts_with(&expanded) {
        return Err("maintainer splice plan must be outside the input and output roots".into());
    }
    let expected = parse(&read_regular(&plan_path)?, "maintainer plan")?;
    let manifest_path = manifest
        .strip_prefix(expanded_root)
        .or_else(|_| manifest.strip_prefix(&expanded))
        .unwrap_or(manifest);
    let manifest = scoped_file(&expanded, manifest_path)?;
    let bytes = read_regular(&manifest)?;
    verify_bytes(&bytes, manifest_sha256, "prepared splice manifest")?;
    let actual = parse(&bytes, "prepared splice manifest")?;
    verify_scope(&expected, &actual)?;

    let mut seen_original = BTreeSet::new();
    let mut seen_expanded = BTreeSet::new();
    let mut output = Vec::new();
    for module in expected.module_order {
        let pin = &expected.modules[&module];
        let original_path = scoped_file(&original, &pin.original)?;
        let expanded_path = scoped_file(&expanded, &pin.expanded)?;
        if original_path.starts_with(&expanded)
            || !seen_original.insert(original_path.clone())
            || !seen_expanded.insert(expanded_path.clone())
        {
            return Err(format!(
                "overlapping or non-unique source mapping for {module}"
            ));
        }
        verify_bytes(
            &read_regular(&original_path)?,
            &pin.original_sha256,
            &format!("original source for {module}"),
        )?;
        let bytes = read_regular(&expanded_path)?;
        verify_bytes(
            &bytes,
            &pin.expanded_sha256,
            &format!("expanded source for {module}"),
        )?;
        let text = String::from_utf8(bytes)
            .map_err(|_| format!("expanded source for {module} is not UTF-8"))?;
        output.push(VerifiedExpansion {
            module,
            original: original_path,
            expanded: expanded_path,
            text,
        });
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const ORIGINAL: &str = "module Main where\nmain = print $(pure [| 42 |])\n";
    const EXPANDED: &str = "module Main where\nmain = print (42 :: Int)\n";
    const REVISION: &str = "a6ca1a25bfad06f660cd67df75349cfcda567a8f";
    const GRAPH: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    static UNIQUE: AtomicUsize = AtomicUsize::new(0);

    struct Fixture {
        root: PathBuf,
        original: PathBuf,
        expanded: PathBuf,
        manifest: PathBuf,
        plan: PathBuf,
        locked_digest: String,
        records: String,
    }

    impl Fixture {
        fn create() -> Self {
            let root = std::env::temp_dir().join(format!(
                "mimoid-0365-{}-{}",
                std::process::id(),
                UNIQUE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            let root = fs::canonicalize(root).unwrap();
            let original = root.join("original");
            let expanded = root.join("expanded");
            fs::create_dir(&original).unwrap();
            fs::create_dir(&expanded).unwrap();
            fs::write(original.join("Test.hs"), ORIGINAL).unwrap();
            fs::write(expanded.join("Test.hs"), EXPANDED).unwrap();
            let manifest = expanded.join("manifest.tsv");
            let plan = root.join("maintainer.tsv");
            let records = format!(
                "version\t1\npackage\toptparse-applicative\nrevision\t{REVISION}\n\
                 ghc\t9.14.1\ndependency-graph\t{GRAPH}\nextension\tTemplateHaskell\n\
                 cpp\t-DUSE_TESTS=1\nmodule\tMain\tTest.hs\t{}\tTest.hs\t{}\n",
                sha256(ORIGINAL.as_bytes()).unwrap(),
                sha256(EXPANDED.as_bytes()).unwrap()
            );
            fs::write(&manifest, &records).unwrap();
            fs::write(&plan, &records).unwrap();
            Self {
                root,
                original,
                expanded,
                manifest,
                plan,
                locked_digest: sha256(records.as_bytes()).unwrap(),
                records,
            }
        }

        fn verify(&self, digest: &str) -> Result<Vec<VerifiedExpansion>, String> {
            verify_approved(
                &self.manifest,
                &self.original,
                &self.expanded,
                &self.plan,
                digest,
            )
        }

        fn replace_manifest(&self, records: &str) -> String {
            fs::write(&self.manifest, records).unwrap();
            sha256(records.as_bytes()).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn root_adr0365_i2_returns_the_verified_expansion() {
        let fixture = Fixture::create();
        let selected = fixture.verify(&fixture.locked_digest).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].module, "Main");
        assert_eq!(selected[0].original, fixture.original.join("Test.hs"));
        assert_eq!(selected[0].expanded, fixture.expanded.join("Test.hs"));
        fs::write(&selected[0].expanded, "changed after admission").unwrap();
        assert_eq!(selected[0].text, EXPANDED);
    }

    #[test]
    fn root_adr0365_i2_rejects_changed_source_and_expansion() {
        let fixture = Fixture::create();
        fs::write(
            fixture.original.join("Test.hs"),
            ORIGINAL.replace("42", "41"),
        )
        .unwrap();
        assert!(
            fixture
                .verify(&fixture.locked_digest)
                .unwrap_err()
                .contains("original source")
        );
        fs::write(fixture.original.join("Test.hs"), ORIGINAL).unwrap();
        fs::write(
            fixture.expanded.join("Test.hs"),
            EXPANDED.replace("42", "41"),
        )
        .unwrap();
        assert!(
            fixture
                .verify(&fixture.locked_digest)
                .unwrap_err()
                .contains("expanded source")
        );
    }

    #[test]
    fn root_adr0365_i1_i2_rejects_untrusted_manifest_even_with_matching_file_digests() {
        let fixture = Fixture::create();
        fixture.replace_manifest(&format!("{}# added by upstream\n", fixture.records));
        assert_eq!(
            fixture.verify(&fixture.locked_digest).unwrap_err(),
            "prepared splice manifest: SHA-256 mismatch"
        );
        let error = verify_approved(
            &fixture.manifest,
            &fixture.original,
            &fixture.expanded,
            &fixture.manifest,
            &fixture.locked_digest,
        )
        .unwrap_err();
        assert!(error.contains("maintainer splice plan must be outside"));
    }

    #[test]
    fn root_adr0365_i2_rejects_pinned_records_outside_plan_scope() {
        let fixture = Fixture::create();
        let module_row = fixture.records.lines().last().unwrap();
        for (changed, diagnostic) in [
            (
                fixture
                    .records
                    .replace("optparse-applicative", "wrong-package"),
                "package",
            ),
            (
                fixture
                    .records
                    .replace("TemplateHaskell", "TemplateHaskellQuotes"),
                "extensions",
            ),
            (
                format!("{}{module_row}\n", fixture.records),
                "duplicate module",
            ),
            (
                fixture.records.replace(REVISION, &"a".repeat(40)),
                "revision",
            ),
            (fixture.records.replace("9.14.1", "9.12.1"), "GHC version"),
            (
                fixture.records.replace(GRAPH, &"b".repeat(64)),
                "dependency graph",
            ),
            (
                fixture.records.replace("-DUSE_TESTS=1", "-DUSE_TESTS=0"),
                "CPP settings",
            ),
            (
                fixture.records.replace("module\tMain", "module\tOther"),
                "module set",
            ),
            (
                fixture.records.replacen("Test.hs", "Other.hs", 1),
                "pin for Main",
            ),
            (
                fixture.records.replacen("Test.hs", "../Test.hs", 1),
                "relative splice path",
            ),
            (
                format!("{}command\tnot-executed\n", fixture.records),
                "invalid splice manifest record",
            ),
        ] {
            let changed_digest = fixture.replace_manifest(&changed);
            let error = fixture.verify(&changed_digest).unwrap_err();
            assert!(error.contains(diagnostic), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn root_adr0365_i2_rejects_link_to_the_same_bytes_outside_root() {
        let fixture = Fixture::create();
        let external = fixture.root.join("External.hs");
        fs::write(&external, EXPANDED).unwrap();
        fs::remove_file(fixture.expanded.join("Test.hs")).unwrap();
        std::os::unix::fs::symlink(&external, fixture.expanded.join("Test.hs")).unwrap();
        assert!(
            fixture
                .verify(&fixture.locked_digest)
                .unwrap_err()
                .contains("symbolic link")
        );
    }
}
