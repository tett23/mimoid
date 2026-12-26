//! Validate the lock of one upstream suite, then produce its ordered input closure.
//!
//! The versioned TSV format is intentionally data-only. Paths are relative to the
//! directory containing the lock. Nodes and edges retain their input order.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub(crate) sources: Vec<PathBuf>,
    pub(crate) fixtures: Vec<PathBuf>,
    pub(crate) flags: Vec<String>,
    pub(crate) includes: Vec<PathBuf>,
    pub(crate) link_inputs: Vec<PathBuf>,
    pub(crate) resolved_nodes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Source,
    Generated,
    Fixture,
    Link,
    Include,
}

impl Role {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "source" => Ok(Self::Source),
            "generated" => Ok(Self::Generated),
            "fixture" => Ok(Self::Fixture),
            "link" => Ok(Self::Link),
            "include" => Ok(Self::Include),
            _ => Err(format!("unknown input role {text}")),
        }
    }
}

#[derive(Debug, Default)]
struct Node {
    target: String,
    inputs: Vec<(Role, PathBuf, String)>,
    flags: Vec<String>,
    edges: Vec<(String, String)>,
}

pub(crate) fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn sha256(path: &Path) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    let output = Command::new("/usr/bin/shasum")
        .env_clear()
        .args(["-a", "256", "--"])
        .arg(path)
        .output();
    #[cfg(not(target_os = "macos"))]
    let output = Command::new("/usr/bin/sha256sum")
        .env_clear()
        .arg("--")
        .arg(path)
        .output();
    let output = output.map_err(|error| format!("hash {}: {error}", path.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    match stdout.split_ascii_whitespace().next() {
        Some(sum) if output.status.success() && is_sha256(sum) => Ok(sum.to_ascii_lowercase()),
        _ => Err(format!(
            "hash {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

pub(crate) fn verify_digest(path: &Path, expected: &str) -> Result<(), String> {
    if !is_sha256(expected) || !sha256(path)?.eq_ignore_ascii_case(expected) {
        return Err(format!("SHA-256 mismatch for {}", path.display()));
    }
    Ok(())
}

fn bundle_path(root: &Path, input: &Path) -> Result<PathBuf, String> {
    if input.as_os_str().is_empty()
        || input
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!("invalid bundle path {}", input.display()));
    }
    let full = root.join(input);
    let real = fs::canonicalize(&full).map_err(|error| format!("{}: {error}", full.display()))?;
    if !real.starts_with(root) {
        return Err(format!("bundle path leaves its root: {}", full.display()));
    }
    Ok(real)
}

fn locked_flag(text: &str) -> bool {
    // The initial Haskell slice translates Cabal extensions to the driver's syntax.
    // Other adapters must declare the options they can preserve before adding new flags.
    text.strip_prefix("-X").is_some_and(|extension| {
        !extension.is_empty() && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

fn node_mut<'a>(nodes: &'a mut BTreeMap<String, Node>, id: &str) -> Result<&'a mut Node, String> {
    nodes
        .get_mut(id)
        .ok_or_else(|| format!("unknown node {id}"))
}

/// Load one lock and return a validated source, link and fixture closure.
///
/// Record syntax:
/// `version 1`; `root ID`; `node ID ORIGIN PIN COMPONENT TARGET`;
/// `input ID ROLE RELATIVE_PATH SHA256`; `edge ID DEPENDENCY ROLE PROVENANCE`;
/// `flag ID OPTION`. Each field separator is a tab. An include directory uses
/// `-` for SHA256 and must have each consumed file declared separately.
pub(crate) fn load(lock: &Path, target: &str) -> Result<Plan, String> {
    let lock = fs::canonicalize(lock).map_err(|error| format!("{}: {error}", lock.display()))?;
    let root_dir = lock.parent().ok_or("lock has no containing directory")?;
    let text = fs::read_to_string(&lock).map_err(|error| format!("{}: {error}", lock.display()))?;
    let mut records = text.lines().enumerate();
    if records.next().map(|(_, line)| line) != Some("version\t1") {
        return Err("expected dependency lock version 1".into());
    }

    let mut root_node = None;
    let mut nodes = BTreeMap::<String, Node>::new();
    for (index, line) in records {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<_> = line.split('\t').collect();
        let read = || format!("{}:{}: {line}", lock.display(), index + 1);
        if fields
            .iter()
            .any(|field| field.is_empty() || field.chars().any(char::is_control))
        {
            return Err(format!("empty field or control character in {}", read()));
        }
        match fields.as_slice() {
            ["root", id] if root_node.is_none() => root_node = Some(*id),
            ["node", id, _origin, pin, _component, node_target]
                if (pin.len() == 40 || pin.len() == 64)
                    && pin.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                if nodes
                    .insert(
                        (*id).into(),
                        Node {
                            target: (*node_target).into(),
                            ..Node::default()
                        },
                    )
                    .is_some()
                {
                    return Err(format!("duplicate node {id} in {}", read()));
                }
            }
            ["input", id, role, path, digest] => node_mut(&mut nodes, id)?.inputs.push((
                Role::parse(role)?,
                PathBuf::from(path),
                (*digest).into(),
            )),
            ["flag", id, flag] if locked_flag(flag) => {
                node_mut(&mut nodes, id)?.flags.push((*flag).into());
            }
            ["flag", _, flag] => return Err(format!("unsupported option {flag} in {}", read())),
            ["edge", id, dependency, role, provenance]
                if matches!(*role, "build" | "test" | "generate" | "link" | "runtime") =>
            {
                node_mut(&mut nodes, id)?
                    .edges
                    .push(((*dependency).into(), (*provenance).into()));
            }
            _ => return Err(format!("invalid dependency lock record {}", read())),
        }
    }

    let mut closure = Closure {
        nodes: &nodes,
        target,
        root_dir,
        active: Vec::new(),
        visited: BTreeSet::new(),
        verified: BTreeMap::new(),
        plan: Plan::default(),
    };
    closure.visit(root_node.ok_or("dependency lock has no root")?)?;
    Ok(closure.plan)
}

struct Closure<'a> {
    nodes: &'a BTreeMap<String, Node>,
    target: &'a str,
    root_dir: &'a Path,
    active: Vec<String>,
    visited: BTreeSet<String>,
    verified: BTreeMap<PathBuf, String>,
    plan: Plan,
}

impl Closure<'_> {
    fn visit(&mut self, id: &str) -> Result<(), String> {
        if self.visited.contains(id) {
            return Ok(());
        }
        if self.active.iter().any(|node| node == id) {
            let mut cycle = self.active.clone();
            cycle.push(id.into());
            return Err(format!("dependency cycle: {}", cycle.join(" -> ")));
        }
        let node = self
            .nodes
            .get(id)
            .ok_or_else(|| format!("missing dependency node {id}"))?;
        if node.target != "*" && node.target != self.target {
            return Err(format!(
                "target mismatch for {id}: locked {}, requested {}",
                node.target, self.target
            ));
        }
        self.active.push(id.into());
        for (dependency, provenance) in &node.edges {
            self.visit(dependency)
                .map_err(|error| format!("{id} -> {dependency} ({provenance}): {error}"))?;
        }
        for (role, path, expected) in &node.inputs {
            self.add_input(*role, path, expected)
                .map_err(|error| format!("node {id}: {error}"))?;
        }
        self.plan.flags.extend(node.flags.iter().cloned());
        self.plan.resolved_nodes.push(id.into());
        self.active.pop();
        self.visited.insert(id.into());
        Ok(())
    }

    fn add_input(&mut self, role: Role, path: &Path, expected: &str) -> Result<(), String> {
        let actual = bundle_path(self.root_dir, path)?;
        if role == Role::Include {
            if expected != "-" || !actual.is_dir() {
                return Err(format!("invalid include directory {}", actual.display()));
            }
        } else {
            if !actual.is_file() {
                return Err(format!("input is not a file: {}", actual.display()));
            }
            if let Some(verified) = self.verified.get(&actual) {
                if !verified.eq_ignore_ascii_case(expected) {
                    return Err(format!("conflicting SHA-256 for {}", actual.display()));
                }
            } else {
                verify_digest(&actual, expected)?;
                self.verified.insert(actual.clone(), expected.into());
            }
        }

        let inputs = match role {
            Role::Source | Role::Generated => &mut self.plan.sources,
            Role::Fixture => &mut self.plan.fixtures,
            Role::Link => &mut self.plan.link_inputs,
            Role::Include => &mut self.plan.includes,
        };
        if !inputs.contains(&actual) {
            inputs.push(actual);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PIN: &str = "6845fdd1cad92717f6a03cf3975b16c3ec7727cd";
    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    static UNIQUE: AtomicUsize = AtomicUsize::new(0);

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let temp = std::env::temp_dir().join(format!(
                "mimoid-0358-graph-{}-{}",
                std::process::id(),
                UNIQUE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&temp).unwrap();
            Self(temp)
        }

        fn write(&self, file: &str, text: &str) -> PathBuf {
            let path = self.0.join(file);
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn graph(records: &str) -> String {
        format!(
            "version\t1\nnode\ttest\ttest/repo\t{PIN}\ttest\tnative\n\
             node\tlib\ttest/repo\t{PIN}\tlib\t*\nroot\ttest\n{records}"
        )
    }

    #[test]
    fn root_adr0358_i1_i2_a2_builds_the_locked_closure() {
        let dir = Scratch::new();
        for name in ["Main.fs", "A.fs", "B.fs"] {
            dir.write(name, "");
        }
        let records = format!(
            "edge\ttest\tlib\tbuild\ttest.fsproj:3\n\
             input\ttest\tsource\tMain.fs\t{EMPTY}\n\
             input\tlib\tsource\tB.fs\t{EMPTY}\n\
             input\tlib\tsource\tA.fs\t{EMPTY}\n"
        );
        let lock = dir.write("lock.tsv", &graph(&records));
        let first = load(&lock, "native").unwrap();
        let second = load(&lock, "native").unwrap();
        assert_eq!(first.sources, second.sources);
        assert_eq!(first.resolved_nodes, ["lib", "test"]);
        assert_eq!(
            first
                .sources
                .iter()
                .map(|p| p.file_name().unwrap().to_str().unwrap())
                .collect::<Vec<_>>(),
            ["B.fs", "A.fs", "Main.fs"]
        );
    }

    #[test]
    fn root_adr0358_i3_a3_rejects_incomplete_or_invalid_inputs() {
        let dir = Scratch::new();
        dir.write("Main.hs", "module Main where");
        let tests = [
            (
                "edge\ttest\tmissing\tbuild\ttest.cabal:3\n".to_owned(),
                "test.cabal:3",
            ),
            (
                "edge\ttest\tlib\tbuild\ttest.cabal:3\n\
                 edge\tlib\ttest\tbuild\ttest.cabal:9\n"
                    .to_owned(),
                "test -> lib -> test",
            ),
            (
                "flag\ttest\t-fplugin=Missing\n".to_owned(),
                "unsupported option",
            ),
            (
                format!("input\ttest\tsource\tMain.hs\t{EMPTY}\n"),
                "SHA-256 mismatch",
            ),
            (
                format!("input\ttest\tsource\t../outside\t{EMPTY}\n"),
                "invalid bundle path",
            ),
        ];
        for (records, diagnostic) in tests {
            let lock = dir.write("lock.tsv", &graph(&records));
            let error = load(&lock, "native").unwrap_err();
            assert!(error.contains(diagnostic), "{error}");
        }
    }
}
