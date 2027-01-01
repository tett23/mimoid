//! ADR 0373 / ADR 0455 host-side admission for fixed Linux guest materials.
//!
//! Static verification grants no authority to start a VM or execute a workload.
//! Live enforcement must be verified by a trusted guest transport before that
//! boundary can be enabled. Do not treat guest-provided flags or a report file
//! as authority to launch.
//!
//! A separately approved SHA-256 pins the guest plan. Version 1 is TSV:
//! `version 1`, `backend linux-selinux-cgroup2`, `arch aarch64|x86_64`,
//! and one `artifact ROLE BUNDLE_RELATIVE_PATH SHA256` per required role.
//! Version 2 keeps all version 1 roles and adds `qemu`, `qemu-img`,
//! `initramfs`, `kernel-cmdline`, and `input-media`.
//! The existing ADR 0368 closure and ADR 0370 approval remain separate records.

#[path = "guest_qemu.rs"]
pub(crate) mod qemu;

use crate::{closure, graph, splice_manifest};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

const ROLES: &[&str] = &[
    "launcher",
    "image",
    "kernel",
    "selinux-policy",
    "broker",
    "adapter",
    "reference-closure",
    "mimoid-closure",
    "approval",
];
pub(crate) const V2_ROLES: &[&str] = &[
    "launcher",
    "qemu",
    "qemu-img",
    "image",
    "kernel",
    "initramfs",
    "kernel-cmdline",
    "input-media",
    "selinux-policy",
    "broker",
    "adapter",
    "reference-closure",
    "mimoid-closure",
    "approval",
];
const BACKEND: &str = "linux-selinux-cgroup2";

#[derive(Debug)]
pub(crate) struct GuestArtifact {
    pub(crate) path: PathBuf,
    pub(crate) sha256: String,
}

/// These pins were verified against the supplied files. They are not a live
/// guest handle or a declaration about the running kernel or supervisor.
#[derive(Debug)]
pub(crate) struct GuestPlan {
    pub(crate) version: u8,
    pub(crate) arch: String,
    pub(crate) sha256: String,
    pub(crate) artifacts: BTreeMap<String, GuestArtifact>,
    pub(crate) kernel_cmdline: Option<String>,
}

impl GuestPlan {
    /// An authenticated live backend and its behavioral probes are required
    /// in addition to an admitted plan. This build has no such backend.
    pub(crate) fn require_launch(&self) -> Result<(), String> {
        Err(format!(
            "isolation-unsupported: {BACKEND}/{} plan {} passed static validation, but no trusted live guest supervisor has verified SELinux enforcement, inherited authorization, immutable launch inputs, network isolation and cgroup termination",
            self.arch, self.sha256
        ))
    }
}

fn verified_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative = Path::new(relative);
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!("invalid guest bundle path: {}", relative.display()));
    }
    let mut path = root.to_path_buf();
    for component in relative.components() {
        path.push(component);
        if fs::symlink_metadata(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?
            .is_symlink()
        {
            return Err(format!(
                "symbolic link in guest bundle path: {}",
                path.display()
            ));
        }
    }
    let path = fs::canonicalize(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(format!(
            "guest artifact is outside its bundle or not a file: {}",
            path.display()
        ));
    }
    Ok(path)
}

/// Verify the plan and its artifacts, and validate the pinned comparison inputs
/// through the normal closure reader. Never launch any listed artifact.
pub(crate) fn preflight(plan: &Path, approved_plan_sha256: &str) -> Result<GuestPlan, String> {
    let plan = fs::canonicalize(plan).map_err(|error| format!("{}: {error}", plan.display()))?;
    let root = plan
        .parent()
        .ok_or("guest plan has no containing directory")?;
    if !plan.is_file() {
        return Err("guest plan is not a regular file".into());
    }
    let bytes = fs::read(&plan).map_err(|error| format!("{}: {error}", plan.display()))?;
    let digest = splice_manifest::sha256(&bytes)?;
    if !graph::is_sha256(approved_plan_sha256) || !digest.eq_ignore_ascii_case(approved_plan_sha256)
    {
        return Err("guest plan SHA-256 is not approved".into());
    }

    let rows = std::str::from_utf8(&bytes).map_err(|_| "guest plan is not UTF-8")?;
    let mut rows = rows.lines().enumerate();
    let (version, required_roles) = match rows.next().map(|(_, row)| row) {
        Some("version\t1") => (1u8, ROLES),
        Some("version\t2") => (2u8, V2_ROLES),
        _ => return Err("expected guest plan version 1 or 2".into()),
    };
    let mut backend = false;
    let mut arch = None;
    let mut artifacts = BTreeMap::<String, GuestArtifact>::new();
    let mut used_paths = BTreeSet::new();
    for (line, row) in rows {
        if row.is_empty() || row.starts_with('#') {
            continue;
        }
        let fields: Vec<_> = row.split('\t').collect();
        let invalid = || format!("invalid guest plan record on line {}", line + 1);
        if fields
            .iter()
            .any(|value| value.is_empty() || value.chars().any(char::is_control))
        {
            return Err(invalid());
        }
        match fields.as_slice() {
            ["backend", BACKEND] if !backend => backend = true,
            ["arch", value @ ("aarch64" | "x86_64")] if arch.is_none() => {
                arch = Some((*value).to_owned());
            }
            ["artifact", role, relative, sha256]
                if required_roles.contains(role) && graph::is_sha256(sha256) =>
            {
                if artifacts.contains_key(*role) {
                    return Err(format!("duplicate guest artifact role {role}"));
                }
                let path = verified_path(root, relative)?;
                if path == plan || !used_paths.insert(path.clone()) {
                    return Err(format!("guest artifact is aliased: {}", path.display()));
                }
                graph::verify_digest(&path, sha256)
                    .map_err(|error| format!("guest artifact {role}: {error}"))?;
                artifacts.insert(
                    (*role).into(),
                    GuestArtifact {
                        path,
                        sha256: sha256.to_ascii_lowercase(),
                    },
                );
            }
            _ => return Err(invalid()),
        }
    }
    if !backend {
        return Err(format!("expected guest backend {BACKEND}"));
    }
    let arch = arch.ok_or("guest plan has no supported architecture")?;
    for role in required_roles {
        if !artifacts.contains_key(*role) {
            return Err(format!("guest plan is missing {role}"));
        }
    }
    let reference = &artifacts["reference-closure"];
    let mimoid = &artifacts["mimoid-closure"];
    let (ref_norm, mimoid_norm) = closure::verify_pair(&reference.path, &mimoid.path)
        .map_err(|error| format!("guest closure pair: {error}"))?;
    // Static preflight does not hold or authorize a live snapshot. Recheck
    // the digests after the shared closure reader has inspected the files.
    graph::verify_digest(&reference.path, &reference.sha256)?;
    graph::verify_digest(&mimoid.path, &mimoid.sha256)?;
    let kernel_cmdline = if version == 2 {
        let cmdline_artifact = &artifacts["kernel-cmdline"];
        let cmdline =
            qemu::read_verified_kernel_cmdline(&cmdline_artifact.path, &cmdline_artifact.sha256)?;
        let media = &artifacts["input-media"];
        qemu::verify_input_media_against_closures(
            &media.path,
            &media.sha256,
            &ref_norm,
            &mimoid_norm,
        )?;
        Some(cmdline)
    } else {
        None
    };
    Ok(GuestPlan {
        version,
        arch,
        sha256: digest,
        artifacts,
        kernel_cmdline,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const REVISION: &str = "6845fdd1cad92717f6a03cf3975b16c3ec7727cd";

    struct Fixture {
        root: PathBuf,
        plan: PathBuf,
        plan_sha: String,
        text: String,
    }

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "mimoid-0373-preflight-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&root).unwrap();
            let mut text = format!("version\t1\nbackend\t{BACKEND}\narch\taarch64\n");
            for role in ROLES {
                let relative = match *role {
                    "reference-closure" => Self::closure(&root, "reference"),
                    "mimoid-closure" => Self::closure(&root, "mimoid"),
                    other => {
                        fs::write(root.join(other), format!("pinned {other} fixture")).unwrap();
                        (*role).into()
                    }
                };
                let pin = graph::sha256(&root.join(&relative)).unwrap();
                text.push_str(&format!("artifact\t{role}\t{relative}\t{pin}\n"));
            }
            let plan = root.join("approved-guest.tsv");
            fs::write(&plan, &text).unwrap();
            let plan_sha = splice_manifest::sha256(text.as_bytes()).unwrap();
            Self {
                root,
                plan,
                plan_sha,
                text,
            }
        }

        fn closure(root: &Path, engine: &str) -> String {
            let root = root.join(engine);
            fs::create_dir(&root).unwrap();
            let source = root.join("Main.hs");
            let compiler = root.join("compiler");
            fs::write(&source, "main = print (42 :: Int)\n").unwrap();
            fs::write(&compiler, engine).unwrap();
            let source_sha = graph::sha256(&source).unwrap();
            let compiler_sha = graph::sha256(&compiler).unwrap();
            let lock = root.join("lock.tsv");
            fs::write(
                &lock,
                format!(
                    "version\t1\nroot\ttest\nnode\ttest\thaskell/parsec\t{REVISION}\tissue127\t*\ninput\ttest\tsource\tMain.hs\t{source_sha}\n"
                ),
            )
            .unwrap();
            let lock_sha = graph::sha256(&lock).unwrap();
            fs::write(
                root.join("closure.tsv"),
                format!(
                    "version\t1\nengine\t{engine}\nselection\thaskell/parsec\t{REVISION}\tissue127\taarch64-unknown-linux-gnu\tdefault\n\
                     lock\tlock.tsv\t{lock_sha}\ntool\tcompiler\tv1\tfixture\tcompiler\t{compiler_sha}\tnative\n\
                     input\tmain\tsource\tMain.hs\t{source_sha}\napproval\tfixture\narg\tMain.hs\n"
                ),
            ).unwrap();
            format!("{engine}/closure.tsv")
        }

        fn change_plan(&self, text: &str) -> String {
            fs::write(&self.plan, text).unwrap();
            splice_manifest::sha256(text.as_bytes()).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn root_adr0373_i4_static_pins_do_not_authorize_guest_execution() {
        let fixture = Fixture::new();
        let plan = preflight(&fixture.plan, &fixture.plan_sha).unwrap();
        assert_eq!(plan.arch, "aarch64");
        assert_eq!(plan.artifacts.len(), ROLES.len());
        assert!(plan.artifacts["adapter"].path.ends_with("adapter"));
        assert_eq!(plan.sha256, fixture.plan_sha);
        assert!(
            plan.require_launch()
                .unwrap_err()
                .starts_with("isolation-unsupported")
        );
    }

    #[test]
    fn root_adr0373_i4_rejects_unapproved_plan_or_changed_artifact() {
        let fixture = Fixture::new();
        let changed = format!("{}# changed by upstream\n", fixture.text);
        fixture.change_plan(&changed);
        assert!(
            preflight(&fixture.plan, &fixture.plan_sha)
                .unwrap_err()
                .contains("plan SHA-256 is not approved")
        );
        fs::write(&fixture.plan, &fixture.text).unwrap();
        fs::write(fixture.root.join("selinux-policy"), "permissive").unwrap();
        assert!(
            preflight(&fixture.plan, &fixture.plan_sha)
                .unwrap_err()
                .contains("guest artifact selinux-policy: SHA-256 mismatch")
        );
    }

    #[test]
    fn root_adr0373_i4_rejects_guest_claims_and_unbounded_inputs() {
        let fixture = Fixture::new();
        for (text, detail) in [
            (
                format!("{}selinux-enforcing\tyes\n", fixture.text),
                "invalid guest plan record",
            ),
            (
                fixture
                    .text
                    .replace("artifact\timage\timage", "artifact\timage\t../image"),
                "invalid guest bundle path",
            ),
            (
                fixture
                    .text
                    .lines()
                    .filter(|line| !line.starts_with("artifact\tapproval\t"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                "missing approval",
            ),
        ] {
            let digest = fixture.change_plan(&text);
            assert!(
                preflight(&fixture.plan, &digest)
                    .unwrap_err()
                    .contains(detail)
            );
        }
    }

    #[test]
    fn root_adr0373_i5_reuses_frozen_closure_verification() {
        let fixture = Fixture::new();
        fs::write(
            fixture.root.join("mimoid/Main.hs"),
            "main = print (41 :: Int)\n",
        )
        .unwrap();
        let err = preflight(&fixture.plan, &fixture.plan_sha).unwrap_err();
        assert!(err.contains("guest closure pair"), "{err}");
        assert!(err.contains("SHA-256 mismatch"), "{err}");
    }
}
