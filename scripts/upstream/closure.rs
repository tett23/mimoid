//! Compare independently pinned execution inputs without starting any upstream code.

use crate::{graph, inventory};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, PartialEq, Eq)]
struct Selection {
    repository: String,
    revision: String,
    entry: String,
    target: String,
    tests: String,
}

#[derive(Debug)]
struct Manifest {
    selection: Selection,
    inputs: BTreeMap<String, (String, String)>,
    normalized: String,
}

fn path_in(root: &Path, relative: &str) -> Result<PathBuf> {
    let relative = Path::new(relative);
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|item| matches!(item, Component::Normal(_)))
    {
        return Err(format!(
            "invalid bundle-relative path: {}",
            relative.display()
        ));
    }
    let input = root.join(relative);
    let canonical =
        fs::canonicalize(&input).map_err(|error| format!("{}: {error}", input.display()))?;
    if !canonical.starts_with(root) || !canonical.is_file() {
        return Err(format!(
            "file is outside the bundle or unavailable: {}",
            input.display()
        ));
    }
    Ok(canonical)
}

fn read_manifest(manifest: &Path, engine: &str) -> Result<Manifest> {
    let manifest =
        fs::canonicalize(manifest).map_err(|error| format!("{}: {error}", manifest.display()))?;
    let root = manifest
        .parent()
        .ok_or("manifest has no containing directory")?;
    let text = fs::read_to_string(&manifest)
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    let mut lines = text.lines();
    if lines.next() != Some("version\t1") || lines.next() != Some(&format!("engine\t{engine}")) {
        return Err(format!("expected version 1 {engine} closure"));
    }
    let mut selection = None;
    let mut lock = None;
    let mut approval = None;
    let mut tools = BTreeMap::new();
    let mut inputs = BTreeMap::new();
    let mut argv = Vec::new();
    let mut env = BTreeMap::new();
    for (index, line) in lines.enumerate() {
        let fields: Vec<_> = line.split('\t').collect();
        if fields
            .iter()
            .any(|field| field.chars().any(char::is_control))
        {
            return Err(format!("control character in closure line {}", index + 3));
        }
        match fields.as_slice() {
            ["selection", repo, revision, entry, target, tests]
                if selection.is_none()
                    && [repo, entry, target, tests]
                        .iter()
                        .all(|value| !value.is_empty())
                    && revision.len() == 40
                    && revision.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                selection = Some(Selection {
                    repository: (*repo).into(),
                    revision: revision.to_ascii_lowercase(),
                    entry: (*entry).into(),
                    target: (*target).into(),
                    tests: (*tests).into(),
                });
            }
            ["lock", relative, digest] if lock.is_none() => {
                let file = path_in(root, relative)?;
                graph::verify_digest(&file, digest)?;
                lock = Some(((*relative).to_owned(), digest.to_ascii_lowercase(), file));
            }
            ["tool", id, version, origin, relative, digest, capability]
                if [id, version, origin, capability]
                    .iter()
                    .all(|value| !value.is_empty()) =>
            {
                let file = path_in(root, relative)?;
                graph::verify_digest(&file, digest)?;
                if tools
                    .insert(
                        (*id).to_owned(),
                        (
                            (*version).to_owned(),
                            (*origin).to_owned(),
                            format!("{relative}\t{}\t{capability}", digest.to_ascii_lowercase()),
                        ),
                    )
                    .is_some()
                {
                    return Err(format!("duplicate tool ID {id}"));
                }
            }
            ["input", id, role, relative, digest]
                if !id.is_empty()
                    && matches!(
                        *role,
                        "source"
                            | "fixture"
                            | "shared-generated"
                            | "generated"
                            | "foreign-source"
                            | "reference-artifact"
                    ) =>
            {
                if engine == "mimoid" && *role == "reference-artifact" {
                    return Err("reference artifact is forbidden in the Mimoid manifest".into());
                }
                let file = path_in(root, relative)?;
                graph::verify_digest(&file, digest)?;
                if inputs
                    .insert(
                        (*id).to_owned(),
                        (
                            (*role).to_owned(),
                            format!("{relative}\t{}", digest.to_ascii_lowercase()),
                        ),
                    )
                    .is_some()
                {
                    return Err(format!("duplicate input ID {id}"));
                }
            }
            ["arg", value] => argv.push((*value).to_owned()),
            ["env", name, value] if !name.is_empty() && !name.contains('=') => {
                if env
                    .insert((*name).to_owned(), (*value).to_owned())
                    .is_some()
                {
                    return Err(format!("duplicate environment key {name}"));
                }
            }
            ["approval", id] if approval.is_none() && !id.is_empty() => {
                approval = Some((*id).to_owned())
            }
            _ => return Err(format!("invalid closure line {}", index + 3)),
        }
    }
    let selection = selection.ok_or("no pinned selection")?;
    let (lock_relative, lock_digest, lock) = lock.ok_or("no dependency lock")?;
    let approval = approval.ok_or("no approval identity")?;
    if tools.is_empty() || inputs.is_empty() || argv.is_empty() {
        return Err("closure requires at least one tool, input and argument".into());
    }
    let plan = graph::load(&lock, &selection.target)?;
    let graph_text = fs::read_to_string(&lock).map_err(|error| error.to_string())?;
    let root_id = graph_text
        .lines()
        .find_map(|line| line.strip_prefix("root\t"))
        .ok_or("no root in dependency lock")?;
    let root_matches = graph_text.lines().any(|line| {
        let fields: Vec<_> = line.split('\t').collect();
        matches!(fields.as_slice(), ["node", id, repository, pin, entry, _]
            if *id == root_id && *repository == selection.repository
                && pin.eq_ignore_ascii_case(&selection.revision) && *entry == selection.entry)
    });
    if !root_matches {
        return Err(
            "dependency root does not identify the selected repository, pin and entry".into(),
        );
    }

    let listed: BTreeSet<_> = inputs
        .values()
        .filter_map(|(_, value)| value.split_once('\t'))
        .map(|(relative, _)| path_in(root, relative))
        .collect::<Result<_>>()?;
    if plan
        .sources
        .iter()
        .chain(&plan.fixtures)
        .chain(&plan.link_inputs)
        .any(|input| !listed.contains(input))
    {
        return Err("dependency lock uses a file absent from the closure manifest".into());
    }
    if engine == "mimoid" && !plan.link_inputs.is_empty() {
        return Err("Mimoid closure verification currently accepts source-only plans".into());
    }
    let mut normalized = format!(
        "version\t1\nengine\t{engine}\nselection\t{}\t{}\t{}\t{}\t{}\nlock\t{lock_relative}\t{lock_digest}\napproval\t{approval}\n",
        selection.repository,
        selection.revision,
        selection.entry,
        selection.target,
        selection.tests
    );
    for (id, (version, origin, record)) in &tools {
        normalized.push_str(&format!("tool\t{id}\t{version}\t{origin}\t{record}\n"));
    }
    for (id, (role, record)) in &inputs {
        normalized.push_str(&format!("input\t{id}\t{role}\t{record}\n"));
    }
    for value in &argv {
        normalized.push_str(&format!("arg\t{value}\n"));
    }
    for (name, value) in &env {
        normalized.push_str(&format!("env\t{name}\t{value}\n"));
    }
    Ok(Manifest {
        selection,
        inputs,
        normalized,
    })
}

fn compare_manifests(reference: &Manifest, candidate: &Manifest) -> Result<()> {
    if reference.selection != candidate.selection {
        return Err("reference and Mimoid select different upstream inputs".into());
    }
    let shared_inputs = |manifest: &Manifest| {
        manifest
            .inputs
            .iter()
            .filter(|(_, (role, _))| {
                matches!(role.as_str(), "source" | "fixture" | "shared-generated")
            })
            .map(|(id, (role, value))| {
                let digest = value
                    .rsplit_once('\t')
                    .map(|(_, digest)| digest)
                    .unwrap_or_default();
                (id.clone(), (role.clone(), digest.to_owned()))
            })
            .collect::<BTreeMap<_, _>>()
    };
    if shared_inputs(reference).is_empty() || shared_inputs(reference) != shared_inputs(candidate) {
        return Err("reference and Mimoid shared input identities differ".into());
    }
    Ok(())
}

pub fn verify_pair(reference: &Path, candidate: &Path) -> Result<(String, String)> {
    let reference = read_manifest(reference, "reference")?;
    let candidate = read_manifest(candidate, "mimoid")?;
    compare_manifests(&reference, &candidate)?;
    Ok((reference.normalized, candidate.normalized))
}

fn read_blocked(path: &Path) -> Result<String> {
    let note = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let fields: Vec<_> = note.trim_end_matches(['\n', '\r']).split('\t').collect();
    let [stage, detail, evidence] = fields.as_slice() else {
        return Err("expected blocked stage, detail and evidence".into());
    };
    if !matches!(
        *stage,
        "selection-undiscovered"
            | "adapter-unsupported"
            | "approval-missing"
            | "isolation-unsupported"
            | "toolchain-unavailable"
            | "dependency-acquisition"
            | "dependency-resolution"
            | "generation-failed"
            | "input-mismatch"
    ) || [detail, evidence]
        .iter()
        .any(|value| value.is_empty() || value.chars().any(char::is_control))
    {
        return Err("invalid blocked stage, detail or evidence".into());
    }
    Ok(format!("{stage}: {detail} ({evidence})"))
}

/// Report the manifest-verification stage for all pinned rows. Tool execution
/// and complete test selection remain separate evidence.
pub fn account(project: &Path, bundles: &Path, writer: &mut impl Write) -> Result<()> {
    writeln!(
        writer,
        "language\trepository\trevision\treference\tmimoid\tcomparison"
    )
    .map_err(|error| error.to_string())?;
    for row in inventory::read(project)? {
        let directory = bundles
            .join(row.language)
            .join(row.repository.replace('/', "__"));
        let for_engine = |engine: &str| {
            let path = directory.join(format!("{engine}.tsv"));
            let blocked = directory.join(format!("{engine}.blocked.tsv"));
            if blocked.is_file() {
                if path.is_file() {
                    return Err("manifest and blocked record conflict".into());
                }
                return Err(read_blocked(&blocked)?);
            }
            if !path.is_file() {
                return Err("manifest-missing".into());
            }
            let manifest = read_manifest(&path, engine)?;
            if manifest.selection.repository != row.repository
                || manifest.selection.revision != row.revision
            {
                return Err("fixed-inventory-selection-mismatch".into());
            }
            Ok(manifest)
        };
        let reference = for_engine("reference");
        let candidate = for_engine("mimoid");
        let summarize = |outcome: &Result<Manifest>| match outcome {
            Ok(_) => String::from("manifest-verified"),
            Err(error) => error.replace(['\r', '\n', '\t'], " "),
        };
        let comparison = match (&reference, &candidate) {
            (Ok(reference), Ok(candidate)) => compare_manifests(reference, candidate)
                .map(|()| String::from("input-pair-verified"))
                .unwrap_or_else(|error| error),
            _ => "not-compared".into(),
        };
        writeln!(
            writer,
            "{}\t{}\t{}\t{}\t{}\t{comparison}",
            row.language,
            row.repository,
            row.revision,
            summarize(&reference),
            summarize(&candidate)
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    const REVISION: &str = "6845fdd1cad92717f6a03cf3975b16c3ec7727cd";

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "mimoid-closure-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(root: &Path, engine: &str, tool: &str, args: &[&str]) -> PathBuf {
        let source = root.join("Main.hs");
        fs::write(&source, "main = putStrLn \"42\"\n").unwrap();
        let source_digest = graph::sha256(&source).unwrap();
        let lock = root.join("lock.tsv");
        fs::write(
            &lock,
            format!(
                "version\t1\nroot\tmain\nnode\tmain\thaskell/parsec\t{REVISION}\tissue127\tnative\ninput\tmain\tsource\tMain.hs\t{source_digest}\n"
            ),
        )
        .unwrap();
        fs::write(root.join("compiler"), tool).unwrap();
        let tool_digest = graph::sha256(&root.join("compiler")).unwrap();
        let lock_digest = graph::sha256(&lock).unwrap();
        let manifest = root.join("manifest.tsv");
        let mut text = format!(
            "version\t1\nengine\t{engine}\nselection\thaskell/parsec\t{REVISION}\tissue127\tnative\tdefault\nlock\tlock.tsv\t{lock_digest}\ntool\tcompiler\tv1\tfixture\tcompiler\t{tool_digest}\tnative\ninput\tmain\tsource\tMain.hs\t{source_digest}\napproval\tfixture-approval\n",
        );
        for arg in args {
            text.push_str(&format!("arg\t{arg}\n"));
        }
        fs::write(&manifest, text).unwrap();
        manifest
    }

    #[test]
    fn root_adr0368_i2_i3_a3_replays_frozen_inputs() {
        let reference_root = Temp::new();
        let mimoid_root = Temp::new();
        let replay = Temp::new();
        let reference = fixture(&reference_root.0, "reference", "ghc", &["first", ""]);
        let candidate = fixture(&mimoid_root.0, "mimoid", "mimoid", &["first", "second"]);
        let equivalent = fixture(&replay.0, "mimoid", "mimoid", &["first", "second"]);
        let (_, normalized) = verify_pair(&reference, &candidate).unwrap();
        assert_eq!(normalized, verify_pair(&reference, &equivalent).unwrap().1);
        let changed = fixture(&replay.0, "mimoid", "mimoid", &["second", "first"]);
        assert_ne!(normalized, verify_pair(&reference, &changed).unwrap().1);
        fs::write(mimoid_root.0.join("Main.hs"), "modified").unwrap();
        assert!(
            verify_pair(&reference, &candidate)
                .unwrap_err()
                .contains("SHA-256 mismatch")
        );
    }

    #[test]
    fn root_adr0368_i5_a3_refuses_foreign_reference_artifacts() {
        let reference_root = Temp::new();
        let mimoid_root = Temp::new();
        let reference = fixture(&reference_root.0, "reference", "ghc", &["Main.hs"]);
        let candidate = fixture(&mimoid_root.0, "mimoid", "mimoid", &["Main.hs"]);
        let text = fs::read_to_string(&candidate).unwrap();
        fs::write(
            &candidate,
            text.replace("main\tsource", "main\treference-artifact"),
        )
        .unwrap();
        assert!(
            verify_pair(&reference, &candidate)
                .unwrap_err()
                .contains("forbidden")
        );
    }
    #[test]
    fn root_adr0368_i6_a4_accounts_for_all_libraries() {
        let bundles = Temp::new();
        let mut report = Vec::new();
        account(
            Path::new(env!("MIMOID_SOURCE_ROOT")),
            &bundles.0,
            &mut report,
        )
        .unwrap();
        let report = String::from_utf8(report).unwrap();
        assert_eq!(report.lines().skip(1).count(), 120);
        assert!(
            report
                .lines()
                .skip(1)
                .all(|line| line.ends_with("\tmanifest-missing\tmanifest-missing\tnot-compared"))
        );
    }
    #[test]
    fn root_adr0368_i1_i6_a2_distinguishes_toolchain_and_dependency_blocks() {
        let bundles = Temp::new();
        let library = bundles.0.join("haskell/haskell__parsec");
        fs::create_dir_all(&library).unwrap();
        fs::write(
            library.join("reference.blocked.tsv"),
            "toolchain-unavailable\tcompiler absent\ttool.log\n",
        )
        .unwrap();
        fs::write(
            library.join("mimoid.blocked.tsv"),
            "dependency-resolution\tlocked input absent\tresolver.log\n",
        )
        .unwrap();
        let mut report = Vec::new();
        account(
            Path::new(env!("MIMOID_SOURCE_ROOT")),
            &bundles.0,
            &mut report,
        )
        .unwrap();
        let report = String::from_utf8(report).unwrap();
        assert!(report.contains("toolchain-unavailable: compiler absent (tool.log)\tdependency-resolution: locked input absent (resolver.log)\tnot-compared"));
    }
}
