#![cfg_attr(not(test), allow(dead_code))]
//! Pinned directory enumeration digest, path validation, and literal-only
//! Seatbelt rule emission for `root ADR 0442`.
//!
//! This module does not modify `isolation.rs` yet. Callers must hold a
//! [`VerifiedDirEnum`] (which requires a validated path, no symlinks, no
//! writable-workspace overlap, matching versioned SHA-256, and an explicit
//! [`ImmutabilityGuarantee::ReadOnlyPinned`] attestation) before emitting
//! Seatbelt listing rules.

use crate::graph::is_sha256;
use crate::splice_manifest::sha256;
use std::collections::BTreeSet;
use std::fs;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

/// Domain-separating version prefix for directory enumeration digests.
pub(crate) const DIGEST_VERSION: &[u8] = b"mimoid-dir-enum-v1\0";

/// Allowed direct-child entry kinds under `root ADR 0442`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum EntryKind {
    Regular = 1,
    Directory = 2,
}

/// One validated direct child entry of an enumerated directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DirEntry {
    pub(crate) kind: EntryKind,
    pub(crate) name: Vec<u8>,
}

/// Operator-supplied directory enumeration approval record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DirEnumPin {
    pub(crate) path: PathBuf,
    pub(crate) expected_digest: String,
}

/// Attestation that the directory path and its direct entries cannot be
/// replaced or mutated between preflight verification and child exit (`I3`).
///
/// A single pre-launch check plus a post-exit check alone does NOT guarantee
/// immutability during execution and must pass [`Self::Unverified`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ImmutabilityGuarantee<'a> {
    /// No runtime immutability guarantee (for example, a writable filesystem
    /// or before/after comparison only). Launch MUST be refused.
    Unverified,
    /// Backing store whose resolved path and direct entries remain pinned and
    /// read-only from preflight verification until child exit.
    ReadOnlyPinned { backing: &'a str },
}

/// Witness returned only after path traversal, entry validation, workspace
/// separation, digest comparison, and immutability checks all succeed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct VerifiedDirEnum {
    path: PathBuf,
    digest: String,
    entry_count: usize,
    backing: String,
}

impl VerifiedDirEnum {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn digest(&self) -> &str {
        &self.digest
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.entry_count
    }

    pub(crate) fn backing(&self) -> &str {
        &self.backing
    }
}

/// Encode direct entries deterministically for hashing.
///
/// Format:
/// `DIGEST_VERSION || for entry sorted by raw name bytes: (kind: u8, name_len: u64 BE, name_bytes)`
///
/// `.` and `..` are excluded. Duplicate raw names are rejected.
pub(crate) fn encode_entries(entries: &[DirEntry]) -> Result<Vec<u8>, String> {
    let mut filtered: Vec<&DirEntry> = entries
        .iter()
        .filter(|entry| entry.name != b"." && entry.name != b"..")
        .collect();
    filtered.sort_by(|left, right| left.name.cmp(&right.name));

    let mut seen = BTreeSet::new();
    let mut encoded = Vec::with_capacity(DIGEST_VERSION.len() + filtered.len() * 16);
    encoded.extend_from_slice(DIGEST_VERSION);
    for entry in filtered {
        if entry.name.is_empty() {
            return Err("directory entry name cannot be empty".into());
        }
        if !seen.insert(entry.name.as_slice()) {
            return Err("duplicate directory entry name".into());
        }
        encoded.push(entry.kind as u8);
        let len = u64::try_from(entry.name.len())
            .map_err(|_| "directory entry name length exceeds u64")?;
        encoded.extend_from_slice(&len.to_be_bytes());
        encoded.extend_from_slice(&entry.name);
    }
    Ok(encoded)
}

/// Compute the versioned SHA-256 digest of a slice of direct entries.
pub(crate) fn digest_entries(entries: &[DirEntry]) -> Result<String, String> {
    let encoded = encode_entries(entries)?;
    sha256(&encoded)
}

fn validate_clean_absolute(path: &Path, label: &str) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!("{label} must be absolute: {}", path.display()));
    }
    if !path
        .components()
        .all(|component| matches!(component, Component::RootDir | Component::Normal(_)))
    {
        return Err(format!(
            "{label} must not contain '.' or '..' components: {}",
            path.display()
        ));
    }
    Ok(())
}

fn check_no_workspace_overlap(target: &Path, workspace: &Path) -> Result<(), String> {
    validate_clean_absolute(workspace, "writable workspace")?;
    let overlaps = |candidate: &Path| {
        target == candidate || workspace_is_under(candidate, target) || target.starts_with(candidate)
    };
    if overlaps(workspace) {
        return Err(format!(
            "enumerated directory overlaps writable workspace: {} vs {}",
            target.display(),
            workspace.display()
        ));
    }
    if let Ok(canonical_work) = fs::canonicalize(workspace)
        && overlaps(&canonical_work)
    {
        return Err(format!(
            "enumerated directory overlaps canonical writable workspace: {} vs {}",
            target.display(),
            canonical_work.display()
        ));
    }
    Ok(())
}

fn workspace_is_under(workspace: &Path, ancestor: &Path) -> bool {
    workspace.starts_with(ancestor)
}

/// Walk every component from `protected_root` through `target` without
/// following symlinks. Every component must be a real directory.
#[cfg(unix)]
fn check_no_symlinks_from_root(
    protected_root: &Path,
    target: &Path,
) -> Result<(u64, u64), String> {
    validate_clean_absolute(protected_root, "protected root")?;
    validate_clean_absolute(target, "enumerated directory")?;
    let relative = target.strip_prefix(protected_root).map_err(|_| {
        format!(
            "enumerated directory {} is outside protected root {}",
            target.display(),
            protected_root.display()
        )
    })?;

    let root_meta = fs::symlink_metadata(protected_root)
        .map_err(|error| format!("protected root {}: {error}", protected_root.display()))?;
    if root_meta.file_type().is_symlink() {
        return Err(format!(
            "symlink forbidden at protected root: {}",
            protected_root.display()
        ));
    }
    if !root_meta.file_type().is_dir() {
        return Err(format!(
            "protected root is not a directory: {}",
            protected_root.display()
        ));
    }

    let mut cursor = protected_root.to_path_buf();
    let mut current_meta = root_meta;
    for component in relative.components() {
        let Component::Normal(segment) = component else {
            return Err(format!(
                "invalid path component in enumerated directory: {}",
                target.display()
            ));
        };
        cursor.push(segment);
        current_meta = fs::symlink_metadata(&cursor)
            .map_err(|error| format!("{}: {error}", cursor.display()))?;
        if current_meta.file_type().is_symlink() {
            return Err(format!(
                "symlink forbidden in path component: {}",
                cursor.display()
            ));
        }
        if !current_meta.file_type().is_dir() {
            return Err(format!(
                "path component is not a directory: {}",
                cursor.display()
            ));
        }
    }
    Ok((current_meta.dev(), current_meta.ino()))
}

/// Read and classify direct children of `target`, rejecting symlinks and
/// non-regular / non-directory entries (FIFO, socket, device).
#[cfg(unix)]
pub(crate) fn inspect_directory(
    protected_root: &Path,
    target: &Path,
) -> Result<(Vec<DirEntry>, String), String> {
    let before_id = check_no_symlinks_from_root(protected_root, target)?;
    let mut entries = Vec::new();
    let reader = fs::read_dir(target).map_err(|error| format!("{}: {error}", target.display()))?;
    for item in reader {
        let item = item.map_err(|error| format!("{}: {error}", target.display()))?;
        let name = item.file_name().as_bytes().to_vec();
        if name == b"." || name == b".." {
            continue;
        }
        let child_path = item.path();
        let meta = fs::symlink_metadata(&child_path)
            .map_err(|error| format!("{}: {error}", child_path.display()))?;
        let file_type = meta.file_type();
        let kind = if file_type.is_symlink() {
            return Err(format!(
                "symlink forbidden in direct child: {}",
                child_path.display()
            ));
        } else if file_type.is_file() {
            EntryKind::Regular
        } else if file_type.is_dir() {
            EntryKind::Directory
        } else {
            return Err(format!(
                "unsupported entry type (must be regular file or directory): {}",
                child_path.display()
            ));
        };
        entries.push(DirEntry { kind, name });
    }
    // Sanity check only: a pre/post identity check does NOT satisfy I3.
    let after_id = check_no_symlinks_from_root(protected_root, target)?;
    if before_id != after_id {
        return Err(format!(
            "directory identity changed during inspection: {}",
            target.display()
        ));
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    let digest = digest_entries(&entries)?;
    Ok((entries, digest))
}

#[cfg(not(unix))]
pub(crate) fn inspect_directory(
    _protected_root: &Path,
    _target: &Path,
) -> Result<(Vec<DirEntry>, String), String> {
    Err("directory enumeration pinning requires a Unix host".into())
}

/// Require an explicit read-only immutability attestation before launch (`I3`).
pub(crate) fn require_immutability_for_launch<'a>(
    guarantee: ImmutabilityGuarantee<'a>,
) -> Result<&'a str, String> {
    match guarantee {
        ImmutabilityGuarantee::Unverified => Err(
            "cannot launch: directory immutability cannot be guaranteed between check and child exit"
                .into(),
        ),
        ImmutabilityGuarantee::ReadOnlyPinned { backing } if backing.trim().is_empty() => Err(
            "cannot launch: read-only pinning attestation must identify its immutable backing"
                .into(),
        ),
        ImmutabilityGuarantee::ReadOnlyPinned { backing } => Ok(backing),
    }
}

/// Verify a pinned directory enumeration request before launching a child.
pub(crate) fn verify_pin(
    protected_root: &Path,
    workspace: &Path,
    pin: &DirEnumPin,
    guarantee: ImmutabilityGuarantee<'_>,
) -> Result<VerifiedDirEnum, String> {
    let backing = require_immutability_for_launch(guarantee)?;
    if !is_sha256(&pin.expected_digest) {
        return Err(format!(
            "invalid directory enumeration SHA-256 for {}",
            pin.path.display()
        ));
    }
    validate_clean_absolute(&pin.path, "enumerated directory")?;
    check_no_workspace_overlap(&pin.path, workspace)?;
    let (entries, actual_digest) = inspect_directory(protected_root, &pin.path)?;
    if !actual_digest.eq_ignore_ascii_case(&pin.expected_digest) {
        return Err(format!(
            "directory enumeration SHA-256 mismatch for {}: expected {}, got {}",
            pin.path.display(),
            pin.expected_digest.to_ascii_lowercase(),
            actual_digest
        ));
    }
    Ok(VerifiedDirEnum {
        path: pin.path.clone(),
        digest: actual_digest,
        entry_count: entries.len(),
        backing: backing.to_owned(),
    })
}

fn quoted_literal(path: &Path) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or("enumerated directory paths must be UTF-8 for Seatbelt rules")?;
    if text.chars().any(char::is_control) {
        return Err("enumerated directory paths cannot contain control characters".into());
    }
    Ok(format!(
        "\"{}\"",
        text.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

/// Emit literal-only Seatbelt metadata and directory-listing rules for a
/// verified directory.
///
/// The emitted rules never use `subpath` or wildcards, never grant `file-read*`
/// (content reads require separate per-file approvals), never grant writes, and
/// never grant `file-map-executable`, `process-exec`, or `process-fork`.
pub(crate) fn seatbelt_list_rule(verified: &VerifiedDirEnum) -> Result<String, String> {
    let literal = quoted_literal(verified.path())?;
    let rules = format!(
        "(allow file-read-metadata (literal {literal}))\n\
         (allow file-read-data (literal {literal}))\n"
    );
    verify_rule_boundaries(&rules, verified.path())?;
    Ok(rules)
}

/// Check that emitted Seatbelt rules preserve `I2`: literal-only metadata and
/// listing on the single approved directory, with no derived file content,
/// write, mapping, or process permissions.
pub(crate) fn verify_rule_boundaries(rules: &str, approved_dir: &Path) -> Result<(), String> {
    let literal = quoted_literal(approved_dir)?;
    let expected_meta = format!("(allow file-read-metadata (literal {literal}))");
    let expected_data = format!("(allow file-read-data (literal {literal}))");
    let lines: Vec<&str> = rules.lines().collect();
    if lines.len() != 2 || lines[0] != expected_meta || lines[1] != expected_data {
        return Err(
            "directory enumeration rules must contain only literal metadata and list permissions for the approved directory".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let raw = std::env::temp_dir().canonicalize().unwrap().join(format!(
                "mimoid-adr0442-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&raw).unwrap();
            Self(raw)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn pinned_ro() -> ImmutabilityGuarantee<'static> {
        ImmutabilityGuarantee::ReadOnlyPinned {
            backing: "synthetic-readonly-snapshot",
        }
    }

    #[cfg(unix)]
    fn create_fifo(path: &Path) {
        use std::ffi::CString;
        #[cfg(target_os = "macos")]
        type ModeT = u16;
        #[cfg(not(target_os = "macos"))]
        type ModeT = u32;
        unsafe extern "C" {
            fn mkfifo(path: *const std::ffi::c_char, mode: ModeT) -> std::ffi::c_int;
        }
        let c_path = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: c_path is a valid NUL-terminated path in our temp directory.
        let rc = unsafe { mkfifo(c_path.as_ptr(), 0o600) };
        assert_eq!(rc, 0, "mkfifo failed for {}", path.display());
    }

    #[test]
    fn adr0442_i1_a1_lists_the_pinned_official_sdk() {
        // NOTE: Live official .NET SDK 10.0.405 is not installed on this host
        // (`dotnet not found`). This test uses a synthetic SDK layout mirroring
        // `host/fxr/10.0.16` and `sdk/10.0.405` to verify pinning and rule emission.
        let root = TempDir::new("i1-a1");
        let work = TempDir::new("i1-a1-work");
        let fxr_dir = root.0.join("host/fxr");
        let fxr_ver = fxr_dir.join("10.0.16");
        let sdk_dir = root.0.join("sdk/10.0.405");
        fs::create_dir_all(&fxr_ver).unwrap();
        fs::create_dir_all(&sdk_dir).unwrap();
        fs::write(fxr_ver.join("libhostfxr.dylib"), b"fixture").unwrap();
        fs::write(fxr_dir.join("README.txt"), b"fixture").unwrap();

        let (entries, actual_digest) = inspect_directory(&root.0, &fxr_dir).unwrap();
        assert_eq!(
            entries,
            vec![
                DirEntry {
                    kind: EntryKind::Directory,
                    name: b"10.0.16".to_vec(),
                },
                DirEntry {
                    kind: EntryKind::Regular,
                    name: b"README.txt".to_vec(),
                },
            ]
        );
        assert!(is_sha256(&actual_digest));

        // Order independence and explicit exclusion of `.` and `..`.
        let shuffled_with_dots = vec![
            DirEntry {
                kind: EntryKind::Directory,
                name: b"..".to_vec(),
            },
            DirEntry {
                kind: EntryKind::Regular,
                name: b"README.txt".to_vec(),
            },
            DirEntry {
                kind: EntryKind::Directory,
                name: b".".to_vec(),
            },
            DirEntry {
                kind: EntryKind::Directory,
                name: b"10.0.16".to_vec(),
            },
        ];
        assert_eq!(digest_entries(&shuffled_with_dots).unwrap(), actual_digest);

        // Approved pin passes and emits literal rules for `host/fxr` only.
        let approved = DirEnumPin {
            path: fxr_dir.clone(),
            expected_digest: actual_digest.clone(),
        };
        let verified = verify_pin(&root.0, &work.0, &approved, pinned_ro()).unwrap();
        assert_eq!(verified.path(), fxr_dir.as_path());
        assert_eq!(verified.entry_count(), 2);
        assert_eq!(verified.digest(), actual_digest);
        assert_eq!(verified.backing(), "synthetic-readonly-snapshot");
        let rules = seatbelt_list_rule(&verified).unwrap();
        assert_eq!(
            rules,
            format!(
                "(allow file-read-metadata (literal \"{}\"))\n\
                 (allow file-read-data (literal \"{}\"))\n",
                fxr_dir.display(),
                fxr_dir.display()
            )
        );

        // Control without matching enumeration approval fails closed.
        let unapproved = DirEnumPin {
            path: fxr_dir,
            expected_digest: "0".repeat(64),
        };
        let err = verify_pin(&root.0, &work.0, &unapproved, pinned_ro()).unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");
    }

    #[test]
    fn adr0442_i2_a2_keeps_file_and_process_permissions() {
        let root = TempDir::new("i2-a2");
        let work = root.0.join("workspace");
        let work_sub = work.join("nested");
        let parent = root.0.join("sdk");
        let approved_dir = parent.join("dir");
        let child_dir = approved_dir.join("child");
        let sibling_dir = parent.join("sibling");
        for dir in [&work_sub, &child_dir, &sibling_dir] {
            fs::create_dir_all(dir).unwrap();
        }
        let regular_file = approved_dir.join("file.dll");
        fs::write(&regular_file, b"binary").unwrap();

        let outside_work = TempDir::new("i2-a2-work");
        let (_, digest) = inspect_directory(&root.0, &approved_dir).unwrap();
        let pin = DirEnumPin {
            path: approved_dir.clone(),
            expected_digest: digest.clone(),
        };
        let verified = verify_pin(&root.0, &outside_work.0, &pin, pinned_ro()).unwrap();
        let rules = seatbelt_list_rule(&verified).unwrap();

        // Only literal metadata + directory-data rules for the exact directory.
        for forbidden in [
            "subpath",
            "regex",
            "file-read*",
            "file-write",
            "file-map-executable",
            "process-exec",
            "process-fork",
            "network",
        ] {
            assert!(!rules.contains(forbidden), "unexpected {forbidden} in {rules}");
        }
        assert!(!rules.contains(&format!("\"{}\"", parent.display())));
        assert!(!rules.contains(&format!("\"{}\"", child_dir.display())));
        assert!(!rules.contains(&format!("\"{}\"", sibling_dir.display())));
        assert!(!rules.contains(&format!("\"{}\"", regular_file.display())));

        // Boundary checker rejects any broadened or extra rules.
        let bad_rules = [
            format!("(allow file-read* (literal \"{}\"))\n", approved_dir.display()),
            format!("(allow file-read-data (subpath \"{}\"))\n", approved_dir.display()),
            format!(
                "{rules}(allow file-write-data (literal \"{}\"))\n",
                approved_dir.display()
            ),
            format!(
                "{rules}(allow process-exec (literal \"{}\"))\n",
                regular_file.display()
            ),
        ];
        for bad in bad_rules {
            assert!(verify_rule_boundaries(&bad, &approved_dir).is_err());
        }

        // Workspace overlap rejections: equal, ancestor, and descendant.
        let (_, work_digest) = inspect_directory(&root.0, &work).unwrap();
        let (_, root_digest) = inspect_directory(&root.0, &root.0).unwrap();
        let (_, sub_digest) = inspect_directory(&root.0, &work_sub).unwrap();
        for (target, d) in [
            (&work, &work_digest),
            (&root.0, &root_digest),
            (&work_sub, &sub_digest),
        ] {
            let err = verify_pin(
                &root.0,
                &work,
                &DirEnumPin {
                    path: target.clone(),
                    expected_digest: d.clone(),
                },
                pinned_ro(),
            )
            .unwrap_err();
            assert!(err.contains("overlaps"), "{err}");
        }

        // Regular file cannot be approved as an enumerated directory.
        let err = inspect_directory(&root.0, &regular_file).unwrap_err();
        assert!(err.contains("not a directory"), "{err}");

        // Escaping quotes/backslashes succeeds; control characters are rejected.
        let tricky = root.0.join("dir\"with\\slash");
        fs::create_dir(&tricky).unwrap();
        let (_, tricky_digest) = inspect_directory(&root.0, &tricky).unwrap();
        let tricky_verified = verify_pin(
            &root.0,
            &outside_work.0,
            &DirEnumPin {
                path: tricky.clone(),
                expected_digest: tricky_digest,
            },
            pinned_ro(),
        )
        .unwrap();
        let tricky_rules = seatbelt_list_rule(&tricky_verified).unwrap();
        assert!(tricky_rules.contains("dir\\\"with\\\\slash"), "{tricky_rules}");
        assert!(verify_rule_boundaries(&tricky_rules, &tricky).is_ok());
        assert!(quoted_literal(Path::new("/tmp/bad\npath")).is_err());
    }

    #[test]
    fn adr0442_i3_a3_rejects_unpinned_directory_entries() {
        let root = TempDir::new("i3-a3");
        let work = TempDir::new("i3-a3-work");
        let target = root.0.join("stage/target");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("alpha"), b"a").unwrap();
        fs::create_dir(target.join("beta")).unwrap();

        let (_, base_digest) = inspect_directory(&root.0, &target).unwrap();
        let base_pin = DirEnumPin {
            path: target.clone(),
            expected_digest: base_digest.clone(),
        };

        // Pre-check passes with pinned read-only backing, refuses when unverified.
        assert!(verify_pin(&root.0, &work.0, &base_pin, pinned_ro()).is_ok());
        let err = verify_pin(
            &root.0,
            &work.0,
            &base_pin,
            ImmutabilityGuarantee::Unverified,
        )
        .unwrap_err();
        assert!(err.contains("cannot be guaranteed"), "{err}");
        let err = verify_pin(
            &root.0,
            &work.0,
            &base_pin,
            ImmutabilityGuarantee::ReadOnlyPinned { backing: "   " },
        )
        .unwrap_err();
        assert!(err.contains("immutable backing"), "{err}");

        // Addition is rejected.
        fs::write(target.join("extra"), b"x").unwrap();
        let err = verify_pin(&root.0, &work.0, &base_pin, pinned_ro()).unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");
        fs::remove_file(target.join("extra")).unwrap();

        // Rename is rejected (same entry count, different raw bytes).
        fs::rename(target.join("alpha"), target.join("gamma")).unwrap();
        let err = verify_pin(&root.0, &work.0, &base_pin, pinned_ro()).unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");
        fs::rename(target.join("gamma"), target.join("alpha")).unwrap();

        // Type change (file -> directory with identical name) is rejected.
        fs::remove_file(target.join("alpha")).unwrap();
        fs::create_dir(target.join("alpha")).unwrap();
        let err = verify_pin(&root.0, &work.0, &base_pin, pinned_ro()).unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");
        fs::remove_dir(target.join("alpha")).unwrap();
        fs::write(target.join("alpha"), b"a").unwrap();

        // Direct child symlink is rejected.
        let link_child = target.join("link");
        symlink(target.join("alpha"), &link_child).unwrap();
        let err = inspect_directory(&root.0, &target).unwrap_err();
        assert!(err.contains("symlink forbidden in direct child"), "{err}");
        fs::remove_file(&link_child).unwrap();

        // Symlink in protected root, intermediate component, or target is rejected.
        let real_dir = root.0.join("real");
        fs::create_dir(&real_dir).unwrap();
        let link_root = root.0.join("link-root");
        symlink(&real_dir, &link_root).unwrap();
        let err = inspect_directory(&link_root, &link_root).unwrap_err();
        assert!(err.contains("symlink forbidden at protected root"), "{err}");
        let err = inspect_directory(&root.0, &link_root).unwrap_err();
        assert!(err.contains("symlink forbidden in path component"), "{err}");
        let nested_via_link = link_root.join("sub");
        fs::create_dir(real_dir.join("sub")).unwrap();
        let err = inspect_directory(&root.0, &nested_via_link).unwrap_err();
        assert!(err.contains("symlink forbidden in path component"), "{err}");

        // Non-regular / non-dir direct child (FIFO) is rejected.
        let fifo = target.join("pipe");
        create_fifo(&fifo);
        let err = inspect_directory(&root.0, &target).unwrap_err();
        assert!(err.contains("unsupported entry type"), "{err}");
        fs::remove_file(&fifo).unwrap();

        // Target outside protected root, relative path, or `..` component is rejected.
        assert!(inspect_directory(&root.0, &work.0).is_err());
        assert!(inspect_directory(&root.0, Path::new("stage/target")).is_err());
        assert!(inspect_directory(&root.0, &root.0.join("stage/../stage/target")).is_err());

        // Malformed digest is rejected.
        let err = verify_pin(
            &root.0,
            &work.0,
            &DirEnumPin {
                path: target.clone(),
                expected_digest: "not-a-sha256".into(),
            },
            pinned_ro(),
        )
        .unwrap_err();
        assert!(err.contains("invalid directory enumeration SHA-256"), "{err}");

        // Raw byte sort order (ASCII uppercase before lowercase, high bytes preserved)
        // and duplicate rejection.
        let encoded_a = encode_entries(&[
            DirEntry {
                kind: EntryKind::Regular,
                name: b"a".to_vec(),
            },
            DirEntry {
                kind: EntryKind::Regular,
                name: b"B".to_vec(),
            },
            DirEntry {
                kind: EntryKind::Regular,
                name: b"\xff".to_vec(),
            },
            DirEntry {
                kind: EntryKind::Regular,
                name: b"\xfe".to_vec(),
            },
        ])
        .unwrap();
        let pos = |needle: &[u8]| {
            encoded_a
                .windows(needle.len())
                .position(|window| window == needle)
                .unwrap()
        };
        assert!(encoded_a.starts_with(DIGEST_VERSION));
        assert!(pos(b"\x01\0\0\0\0\0\0\0\x01B") < pos(b"\x01\0\0\0\0\0\0\0\x01a"));
        assert!(pos(b"\x01\0\0\0\0\0\0\0\x01\xfe") < pos(b"\x01\0\0\0\0\0\0\0\x01\xff"));
        assert!(
            encode_entries(&[
                DirEntry {
                    kind: EntryKind::Regular,
                    name: b"dup".to_vec(),
                },
                DirEntry {
                    kind: EntryKind::Directory,
                    name: b"dup".to_vec(),
                },
            ])
            .is_err()
        );
    }
}
