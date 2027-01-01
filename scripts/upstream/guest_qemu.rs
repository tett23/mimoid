//! ADR 0455 static QEMU boot configuration, USTAR media, and overlay checks.
//!
//! All checks in this module are static and grant no authority to launch a VM.
//! Live launch remains blocked by `GuestPlan::require_launch` until a trusted
//! guest supervisor verifies runtime isolation under root ADR 0373.

use crate::guest::{GuestPlan, V2_ROLES};
use crate::{closure, graph, splice_manifest};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const FIXED_OVERLAY_NAME: &str = "overlay.qcow2";
const TAR_BLOCK: usize = 512;

/// Verified BLS expectations that must match the pinned `kernel-cmdline` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlsExpectation {
    pub(crate) root_uuid: String,
    pub(crate) root_subvol: String,
    pub(crate) console: String,
    pub(crate) expected_args: Vec<String>,
}

/// Specification for a per-trial private qcow2 overlay directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OverlaySpec {
    pub(crate) plan_sha256: String,
    pub(crate) trial_id: String,
    pub(crate) dir: PathBuf,
    pub(crate) expected_uid: u32,
    pub(crate) expected_base_inode: Option<u64>,
}

/// Metadata reported for a qcow2 image or overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QcowInfo {
    pub(crate) format: String,
    pub(crate) backing_filename: Option<String>,
    pub(crate) backing_filename_format: Option<String>,
    pub(crate) full_backing_filename: Option<String>,
}

/// Abstraction over `qemu-img info --output=json` so static tests do not
/// require a live hypervisor or host-installed `qemu-img`.
pub(crate) trait QcowInspector {
    fn inspect(&self, path: &Path) -> Result<QcowInfo, String>;
}

/// Production inspector backed by a SHA-256-pinned `qemu-img` binary.
#[derive(Debug, Clone)]
pub(crate) struct PinnedQemuImg {
    pub(crate) binary: PathBuf,
    pub(crate) sha256: String,
}

impl QcowInspector for PinnedQemuImg {
    fn inspect(&self, path: &Path) -> Result<QcowInfo, String> {
        graph::verify_digest(&self.binary, &self.sha256)
            .map_err(|error| format!("pinned qemu-img: {error}"))?;
        let output = Command::new(&self.binary)
            .env_clear()
            .args(["info", "--output=json", "--"])
            .arg(path)
            .output()
            .map_err(|error| format!("run qemu-img info on {}: {error}", path.display()))?;
        if !output.status.success() {
            return Err(format!(
                "qemu-img info failed for {}: {}",
                path.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let text = std::str::from_utf8(&output.stdout)
            .map_err(|_| "qemu-img info output is not UTF-8".to_owned())?;
        parse_qemu_img_info_json(text)
    }
}

/// Static boot configuration assembled from a single approved version 2 plan.
/// Holding this value grants no authority to spawn QEMU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StaticBootConfig {
    pub(crate) plan_sha256: String,
    pub(crate) arch: String,
    pub(crate) launcher: PathBuf,
    pub(crate) qemu: PathBuf,
    pub(crate) qemu_img: PathBuf,
    pub(crate) image: PathBuf,
    pub(crate) kernel: PathBuf,
    pub(crate) initramfs: PathBuf,
    pub(crate) kernel_cmdline: String,
    pub(crate) input_media: PathBuf,
    pub(crate) overlay: PathBuf,
    pub(crate) argv: Vec<String>,
}

/// Parse a pinned `kernel-cmdline` file containing one printable ASCII line
/// terminated by a single LF (`\n`).
pub(crate) fn parse_kernel_cmdline(bytes: &[u8]) -> Result<String, String> {
    let Some(line) = bytes.strip_suffix(b"\n") else {
        return Err("kernel-cmdline must end with a single LF".into());
    };
    if line.is_empty() {
        return Err("kernel-cmdline must not be empty".into());
    }
    if line.iter().any(|&b| !(0x20..=0x7e).contains(&b)) {
        return Err("kernel-cmdline must contain only printable ASCII on a single line".into());
    }
    if line.iter().any(|&b| matches!(b, b'$' | b'`' | b'\\')) {
        return Err("kernel-cmdline must not contain shell expansion characters".into());
    }
    let text = std::str::from_utf8(line)
        .map_err(|_| "kernel-cmdline is not valid ASCII/UTF-8".to_owned())?;
    if text.starts_with(' ') || text.ends_with(' ') || text.contains("  ") {
        return Err("kernel-cmdline must use single spaces between arguments".into());
    }
    Ok(text.to_owned())
}

/// Read `path` once, verify its SHA-256 on those exact bytes, and parse it as
/// a single-line BLS kernel command line without reopening the file.
pub(crate) fn read_verified_kernel_cmdline(
    path: &Path,
    expected_sha256: &str,
) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("kernel-cmdline {}: {error}", path.display()))?;
    let digest = splice_manifest::sha256(&bytes)?;
    if !graph::is_sha256(expected_sha256) || !digest.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "guest artifact kernel-cmdline: SHA-256 mismatch for {}",
            path.display()
        ));
    }
    parse_kernel_cmdline(&bytes)
}

/// Verify that a parsed `kernel-cmdline` matches the expected BLS UUID,
/// Btrfs subvolume, serial console, and exact argument sequence/order.
pub(crate) fn verify_bls_cmdline(cmdline: &str, expected: &BlsExpectation) -> Result<(), String> {
    let tokens: Vec<&str> = cmdline.split(' ').collect();
    let expected_uuid_arg = format!("root=UUID={}", expected.root_uuid);
    let expected_subvol_arg = format!("rootflags=subvol={}", expected.root_subvol);
    let expected_console_arg = format!("console={}", expected.console);

    if tokens.iter().filter(|&&t| t == expected_uuid_arg).count() != 1
        || tokens.iter().filter(|t| t.starts_with("root=")).count() != 1
    {
        return Err(format!(
            "BLS root UUID mismatch: expected single {expected_uuid_arg}"
        ));
    }
    if tokens.iter().filter(|&&t| t == expected_subvol_arg).count() != 1
        || tokens.iter().filter(|t| t.starts_with("rootflags=")).count() != 1
    {
        return Err(format!(
            "BLS root subvolume mismatch: expected single {expected_subvol_arg}"
        ));
    }
    if tokens.iter().filter(|&&t| t == expected_console_arg).count() != 1
        || tokens.iter().filter(|t| t.starts_with("console=")).count() != 1
    {
        return Err(format!(
            "BLS console mismatch: expected single {expected_console_arg}"
        ));
    }
    let expected_refs: Vec<&str> = expected.expected_args.iter().map(String::as_str).collect();
    if tokens != expected_refs {
        return Err("BLS kernel-cmdline arguments or order mismatch".into());
    }
    Ok(())
}

/// Reject any caller-supplied `-append` override or arbitrary QEMU arguments.
pub(crate) fn reject_extra_args(extra_args: &[&str]) -> Result<(), String> {
    if extra_args
        .iter()
        .any(|arg| *arg == "-append" || arg.starts_with("-append="))
    {
        return Err("duplicate -append override is forbidden".into());
    }
    if !extra_args.is_empty() {
        return Err("arbitrary QEMU arguments are forbidden".into());
    }
    Ok(())
}

fn validate_media_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.starts_with('/') || path.ends_with('/') {
        return Err(format!("invalid input media path: {path}"));
    }
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(format!("invalid input media path component: {path}"));
        }
        if !component
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
        {
            return Err(format!("disallowed character in input media path: {path}"));
        }
    }
    Ok(())
}

fn parse_ustar_field(field: &[u8], label: &str) -> Result<String, String> {
    let (value, trailing) = match field.iter().position(|&b| b == 0) {
        Some(nul) => (&field[..nul], &field[nul + 1..]),
        None => (field, &[][..]),
    };
    if trailing.iter().any(|&b| b != 0) {
        return Err(format!(
            "non-zero trailing bytes after NUL in USTAR {label}"
        ));
    }
    std::str::from_utf8(value)
        .map(str::to_owned)
        .map_err(|_| format!("USTAR {label} is not UTF-8"))
}

fn parse_ustar_octal(field: &[u8], label: &str) -> Result<u64, String> {
    let trimmed = match field.iter().position(|&b| b == 0) {
        Some(nul) => {
            if field[nul + 1..].iter().any(|&b| b != 0 && b != b' ') {
                return Err(format!("invalid trailing bytes in USTAR {label}"));
            }
            &field[..nul]
        }
        None => field,
    };
    let s = std::str::from_utf8(trimmed)
        .map_err(|_| format!("USTAR {label} is not ASCII"))?
        .trim_matches(' ');
    if s.is_empty() || !s.bytes().all(|b| matches!(b, b'0'..=b'7')) {
        return Err(format!("invalid octal value in USTAR {label}"));
    }
    u64::from_str_radix(s, 8).map_err(|_| format!("overflow in USTAR {label}"))
}

fn verify_ustar_checksum(header: &[u8]) -> Result<(), String> {
    let expected = parse_ustar_octal(&header[148..156], "chksum")?;
    let actual: u64 = header
        .iter()
        .enumerate()
        .map(|(idx, &b)| {
            if (148..156).contains(&idx) {
                u64::from(b' ')
            } else {
                u64::from(b)
            }
        })
        .sum();
    if actual != expected {
        return Err("USTAR header checksum mismatch".into());
    }
    Ok(())
}

/// Parse a strict POSIX USTAR archive into a map of relative path -> lowercase SHA-256.
pub(crate) fn parse_ustar_media(bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    if bytes.len() < TAR_BLOCK * 2 || !bytes.len().is_multiple_of(TAR_BLOCK) {
        return Err("USTAR input media size must be at least 1024 bytes and block-aligned".into());
    }
    let mut entries = BTreeMap::new();
    let mut offset = 0usize;
    let mut saw_eof = false;
    while offset < bytes.len() {
        let header = &bytes[offset..offset + TAR_BLOCK];
        if header.iter().all(|&b| b == 0) {
            if offset + TAR_BLOCK >= bytes.len() {
                return Err("USTAR input media is missing second zero EOF block".into());
            }
            if bytes[offset + TAR_BLOCK..].iter().any(|&b| b != 0) {
                return Err("USTAR input media has non-zero bytes after EOF block".into());
            }
            saw_eof = true;
            break;
        }
        if &header[257..263] != b"ustar\0" || &header[263..265] != b"00" {
            return Err("input media header is not POSIX USTAR".into());
        }
        verify_ustar_checksum(header)?;
        let typeflag = header[156];
        if typeflag != b'0' && typeflag != b'\0' {
            return Err(format!(
                "USTAR input media contains non-regular entry typeflag {typeflag:#x}"
            ));
        }
        let name = parse_ustar_field(&header[0..100], "name")?;
        let prefix = parse_ustar_field(&header[345..500], "prefix")?;
        let full_path = if prefix.is_empty() {
            name
        } else {
            if name.is_empty() {
                return Err("USTAR entry has empty name with non-empty prefix".into());
            }
            format!("{prefix}/{name}")
        };
        validate_media_path(&full_path)?;
        let size = parse_ustar_octal(&header[124..136], "size")?;
        let size_usize =
            usize::try_from(size).map_err(|_| "USTAR entry size overflows usize".to_owned())?;
        let data_start = offset
            .checked_add(TAR_BLOCK)
            .ok_or("USTAR offset overflow")?;
        let data_end = data_start
            .checked_add(size_usize)
            .ok_or("USTAR data end overflow")?;
        let padded_len = size_usize
            .checked_add((TAR_BLOCK - (size_usize % TAR_BLOCK)) % TAR_BLOCK)
            .ok_or("USTAR padded length overflow")?;
        let next_offset = data_start
            .checked_add(padded_len)
            .ok_or("USTAR next offset overflow")?;
        if next_offset > bytes.len() {
            return Err(format!("truncated USTAR entry: {full_path}"));
        }
        if bytes[data_end..next_offset].iter().any(|&b| b != 0) {
            return Err(format!("non-zero padding in USTAR entry: {full_path}"));
        }
        let digest = splice_manifest::sha256(&bytes[data_start..data_end])?;
        if entries.insert(full_path.clone(), digest).is_some() {
            return Err(format!("duplicate or aliased USTAR entry: {full_path}"));
        }
        offset = next_offset;
    }
    if !saw_eof {
        return Err("USTAR input media is missing EOF zero blocks".into());
    }
    Ok(entries)
}

fn shared_inputs_from_normalized(normalized: &str) -> Result<BTreeMap<String, String>, String> {
    let mut map = BTreeMap::new();
    for line in normalized.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        if let ["input", _id, role, relative, digest] = fields.as_slice()
            && matches!(*role, "source" | "fixture" | "shared-generated")
        {
            validate_media_path(relative)?;
            let digest = digest.to_ascii_lowercase();
            if let Some(existing) = map.insert((*relative).to_owned(), digest.clone())
                && existing != digest
            {
                return Err(format!("conflicting closure digest for {relative}"));
            }
        }
    }
    if map.is_empty() {
        return Err("closure has no shared inputs for sealed input media".into());
    }
    Ok(map)
}

/// Verify the sealed `input-media` archive bytes and SHA-256 against both the
/// reference and Mimoid normalized closure records.
pub(crate) fn verify_input_media_against_closures(
    media_path: &Path,
    expected_media_sha256: &str,
    reference_normalized: &str,
    mimoid_normalized: &str,
) -> Result<BTreeMap<String, String>, String> {
    let bytes =
        fs::read(media_path).map_err(|error| format!("input-media {}: {error}", media_path.display()))?;
    let digest = splice_manifest::sha256(&bytes)?;
    if !graph::is_sha256(expected_media_sha256)
        || !digest.eq_ignore_ascii_case(expected_media_sha256)
    {
        return Err(format!(
            "guest artifact input-media: SHA-256 mismatch for {}",
            media_path.display()
        ));
    }
    let media_entries = parse_ustar_media(&bytes)?;
    let reference_inputs = shared_inputs_from_normalized(reference_normalized)?;
    let mimoid_inputs = shared_inputs_from_normalized(mimoid_normalized)?;
    if reference_inputs != mimoid_inputs {
        return Err("reference and Mimoid sealed input media expectations differ".into());
    }
    for (path, expected_digest) in &reference_inputs {
        match media_entries.get(path) {
            None => return Err(format!("input media is missing pinned file: {path}")),
            Some(actual) if actual != expected_digest => {
                return Err(format!("input media content mismatch for {path}"));
            }
            Some(_) => {}
        }
    }
    for path in media_entries.keys() {
        if !reference_inputs.contains_key(path) {
            return Err(format!("input media contains unexpected file: {path}"));
        }
    }
    Ok(media_entries)
}

fn validate_trial_id(trial_id: &str) -> Result<(), String> {
    if trial_id.is_empty()
        || trial_id == "."
        || trial_id == ".."
        || !trial_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(format!("invalid overlay trial id: {trial_id}"));
    }
    Ok(())
}

fn verify_private_dir(dir: &Path, expected_uid: u32) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(dir)
        .map_err(|error| format!("overlay directory {}: {error}", dir.display()))?;
    if meta.is_symlink() || !meta.is_dir() {
        return Err(format!(
            "overlay directory is a symlink or not a directory: {}",
            dir.display()
        ));
    }
    let canonical =
        fs::canonicalize(dir).map_err(|error| format!("overlay directory {}: {error}", dir.display()))?;
    if canonical != dir {
        return Err(format!(
            "overlay directory path contains symlink or non-canonical component: {}",
            dir.display()
        ));
    }
    let mode = meta.mode() & 0o7777;
    if mode != 0o700 {
        return Err(format!(
            "overlay directory {} must have mode 0700, got {mode:04o}",
            dir.display()
        ));
    }
    if meta.uid() != expected_uid {
        return Err(format!(
            "overlay directory {} owner UID mismatch: expected {expected_uid}, got {}",
            dir.display(),
            meta.uid()
        ));
    }
    Ok(canonical)
}

/// Ensure the private overlay directory is ready for a brand-new overlay file
/// and rejects any pre-existing overlay (including symlinks).
pub(crate) fn ensure_fresh_overlay_target(dir: &Path, expected_uid: u32) -> Result<PathBuf, String> {
    let canonical_dir = verify_private_dir(dir, expected_uid)?;
    let overlay = canonical_dir.join(FIXED_OVERLAY_NAME);
    match fs::symlink_metadata(&overlay) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(overlay),
        Ok(_) => Err(format!(
            "overlay target already exists: {}",
            overlay.display()
        )),
        Err(error) => Err(format!("overlay target {}: {error}", overlay.display())),
    }
}

/// Verify the fixed guest base image is a standalone qcow2 with no external backing.
pub(crate) fn verify_base_image(
    base_image: &Path,
    expected_sha256: &str,
    expected_inode: Option<u64>,
    inspector: &dyn QcowInspector,
) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(base_image)
        .map_err(|error| format!("base image {}: {error}", base_image.display()))?;
    if meta.is_symlink() || !meta.is_file() {
        return Err(format!(
            "base image is a symlink or not a regular file: {}",
            base_image.display()
        ));
    }
    let canonical = fs::canonicalize(base_image)
        .map_err(|error| format!("base image {}: {error}", base_image.display()))?;
    if let Some(expected_ino) = expected_inode
        && meta.ino() != expected_ino
    {
        return Err(format!(
            "base image inode mismatch: expected {expected_ino}, got {}",
            meta.ino()
        ));
    }
    graph::verify_digest(&canonical, expected_sha256)
        .map_err(|error| format!("base image: {error}"))?;
    let info = inspector.inspect(&canonical)?;
    if info.format != "qcow2" {
        return Err(format!(
            "base image must be qcow2, got {}",
            info.format
        ));
    }
    if info.backing_filename.is_some()
        || info.backing_filename_format.is_some()
        || info.full_backing_filename.is_some()
    {
        return Err("base guest image must not have an external backing file".into());
    }
    Ok(canonical)
}

/// Verify an already-created per-trial overlay matches its private directory,
/// owner, fixed name, qcow2 format, and single pinned base image backing.
pub(crate) fn verify_created_overlay(
    spec: &OverlaySpec,
    base_image: &Path,
    base_image_sha256: &str,
    inspector: &dyn QcowInspector,
) -> Result<PathBuf, String> {
    validate_trial_id(&spec.trial_id)?;
    let canonical_dir = verify_private_dir(&spec.dir, spec.expected_uid)?;
    let entries: Vec<_> = fs::read_dir(&canonical_dir)
        .map_err(|error| format!("read overlay dir {}: {error}", canonical_dir.display()))?
        .collect::<Result<_, _>>()
        .map_err(|error| format!("list overlay dir {}: {error}", canonical_dir.display()))?;
    if entries.len() != 1 || entries[0].file_name() != FIXED_OVERLAY_NAME {
        return Err(format!(
            "overlay directory {} must contain only {FIXED_OVERLAY_NAME}",
            canonical_dir.display()
        ));
    }
    let overlay = canonical_dir.join(FIXED_OVERLAY_NAME);
    let overlay_meta = fs::symlink_metadata(&overlay)
        .map_err(|error| format!("overlay {}: {error}", overlay.display()))?;
    if overlay_meta.is_symlink() || !overlay_meta.is_file() {
        return Err(format!(
            "overlay is a symlink or not a regular file: {}",
            overlay.display()
        ));
    }
    if overlay_meta.uid() != spec.expected_uid {
        return Err(format!(
            "overlay {} owner UID mismatch: expected {}, got {}",
            overlay.display(),
            spec.expected_uid,
            overlay_meta.uid()
        ));
    }
    let overlay_mode = overlay_meta.mode() & 0o077;
    if overlay_mode != 0 {
        return Err(format!(
            "overlay {} must not be accessible by group or others (mode {:04o})",
            overlay.display(),
            overlay_meta.mode() & 0o7777
        ));
    }
    let canonical_base = verify_base_image(
        base_image,
        base_image_sha256,
        spec.expected_base_inode,
        inspector,
    )?;
    let base_meta = fs::symlink_metadata(&canonical_base)
        .map_err(|error| format!("base image {}: {error}", canonical_base.display()))?;
    if overlay == canonical_base
        || (overlay_meta.dev() == base_meta.dev() && overlay_meta.ino() == base_meta.ino())
    {
        return Err("overlay must not alias the base guest image".into());
    }
    let info = inspector.inspect(&overlay)?;
    if info.format != "qcow2" {
        return Err(format!("overlay must be qcow2, got {}", info.format));
    }
    if info.backing_filename_format.as_deref() != Some("qcow2") {
        return Err(format!(
            "overlay backing format must be qcow2, got {:?}",
            info.backing_filename_format
        ));
    }
    let expected_base_str = canonical_base.to_string_lossy();
    if info.backing_filename.as_deref() != Some(expected_base_str.as_ref()) {
        return Err(format!(
            "overlay backing path mismatch: expected {expected_base_str}, got {:?}",
            info.backing_filename
        ));
    }
    if let Some(full) = info.full_backing_filename.as_deref()
        && full != expected_base_str.as_ref()
    {
        return Err(format!(
            "overlay full backing path mismatch: expected {expected_base_str}, got {full}"
        ));
    }
    Ok(overlay)
}

fn ensure_drive_safe_path(path: &Path, label: &str) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("{label} path is not UTF-8: {}", path.display()))?;
    if text.is_empty() || text.contains(',') || text.chars().any(char::is_control) {
        return Err(format!(
            "{label} path contains unsupported QEMU drive characters: {text}"
        ));
    }
    Ok(text.to_owned())
}

/// Assemble a static QEMU boot configuration from a single approved version 2 plan.
/// This never launches QEMU or creates any authority to execute the guest.
pub(crate) fn build_static_boot_config(
    plan: &GuestPlan,
    expected_plan_sha256: &str,
    bls: &BlsExpectation,
    overlay_spec: &OverlaySpec,
    extra_args: &[&str],
    inspector: &dyn QcowInspector,
) -> Result<StaticBootConfig, String> {
    if plan.version != 2 {
        return Err("version 2 guest plan is required to assemble boot configuration".into());
    }
    if !graph::is_sha256(expected_plan_sha256)
        || !plan.sha256.eq_ignore_ascii_case(expected_plan_sha256)
    {
        return Err("boot configuration plan SHA-256 mismatch".into());
    }
    if !graph::is_sha256(&overlay_spec.plan_sha256)
        || !overlay_spec.plan_sha256.eq_ignore_ascii_case(&plan.sha256)
    {
        return Err("overlay spec plan SHA-256 does not match guest plan".into());
    }
    reject_extra_args(extra_args)?;

    let mut used_paths = BTreeSet::new();
    for role in V2_ROLES {
        let artifact = plan
            .artifacts
            .get(*role)
            .ok_or_else(|| format!("guest plan is missing {role}"))?;
        if !used_paths.insert(artifact.path.clone()) {
            return Err(format!(
                "guest artifact {role} is aliased: {}",
                artifact.path.display()
            ));
        }
    }

    let cmdline_artifact = &plan.artifacts["kernel-cmdline"];
    let kernel_cmdline =
        read_verified_kernel_cmdline(&cmdline_artifact.path, &cmdline_artifact.sha256)?;
    if let Some(pinned) = plan.kernel_cmdline.as_deref()
        && pinned != kernel_cmdline
    {
        return Err("kernel-cmdline changed after plan preflight".into());
    }
    verify_bls_cmdline(&kernel_cmdline, bls)?;

    let reference = &plan.artifacts["reference-closure"];
    let mimoid = &plan.artifacts["mimoid-closure"];
    let (ref_norm, mimoid_norm) = closure::verify_pair(&reference.path, &mimoid.path)
        .map_err(|error| format!("guest closure pair: {error}"))?;
    graph::verify_digest(&reference.path, &reference.sha256)?;
    graph::verify_digest(&mimoid.path, &mimoid.sha256)?;

    let input_media = &plan.artifacts["input-media"];
    verify_input_media_against_closures(
        &input_media.path,
        &input_media.sha256,
        &ref_norm,
        &mimoid_norm,
    )?;

    let image = &plan.artifacts["image"];
    let overlay = verify_created_overlay(overlay_spec, &image.path, &image.sha256, inspector)?;

    let launcher = plan.artifacts["launcher"].path.clone();
    let qemu = plan.artifacts["qemu"].path.clone();
    let qemu_img = plan.artifacts["qemu-img"].path.clone();
    let kernel = plan.artifacts["kernel"].path.clone();
    let initramfs = plan.artifacts["initramfs"].path.clone();

    let overlay_arg = ensure_drive_safe_path(&overlay, "overlay")?;
    let media_arg = ensure_drive_safe_path(&input_media.path, "input-media")?;
    let argv = vec![
        "-nodefaults".to_owned(),
        "-no-user-config".to_owned(),
        "-kernel".to_owned(),
        kernel.display().to_string(),
        "-initrd".to_owned(),
        initramfs.display().to_string(),
        "-append".to_owned(),
        kernel_cmdline.clone(),
        "-drive".to_owned(),
        format!("file={overlay_arg},format=qcow2,if=virtio"),
        "-drive".to_owned(),
        format!("file={media_arg},format=raw,readonly=on,if=virtio"),
    ];

    let append_positions: Vec<usize> = argv
        .iter()
        .enumerate()
        .filter_map(|(idx, arg)| (arg == "-append").then_some(idx))
        .collect();
    if append_positions.len() != 1
        || argv.get(append_positions[0] + 1).map(String::as_str) != Some(kernel_cmdline.as_str())
    {
        return Err("internal error: generated argv does not bind single -append".into());
    }

    Ok(StaticBootConfig {
        plan_sha256: plan.sha256.clone(),
        arch: plan.arch.clone(),
        launcher,
        qemu,
        qemu_img,
        image: image.path.clone(),
        kernel,
        initramfs,
        kernel_cmdline,
        input_media: input_media.path.clone(),
        overlay,
        argv,
    })
}

/// Minimal strict JSON parser for `qemu-img info --output=json`.
pub(crate) fn parse_qemu_img_info_json(text: &str) -> Result<QcowInfo, String> {
    let mut cursor = JsonCursor::new(text);
    cursor.skip_ws();
    cursor.expect(b'{')?;
    let mut format = None;
    let mut backing_filename = None;
    let mut backing_filename_format = None;
    let mut full_backing_filename = None;

    cursor.skip_ws();
    if cursor.peek() == Some(b'}') {
        return Err("qemu-img info JSON object is empty".into());
    }
    loop {
        cursor.skip_ws();
        let key = cursor.parse_string()?;
        cursor.skip_ws();
        cursor.expect(b':')?;
        cursor.skip_ws();
        match key.as_str() {
            "format" => format = Some(cursor.parse_string()?),
            "backing-filename" => backing_filename = Some(cursor.parse_string()?),
            "backing-filename-format" => backing_filename_format = Some(cursor.parse_string()?),
            "full-backing-filename" => full_backing_filename = Some(cursor.parse_string()?),
            _ => cursor.skip_value()?,
        }
        cursor.skip_ws();
        match cursor.next() {
            Some(b',') => continue,
            Some(b'}') => break,
            _ => return Err("malformed qemu-img info JSON object".into()),
        }
    }
    cursor.skip_ws();
    if cursor.peek().is_some() {
        return Err("trailing data after qemu-img info JSON object".into());
    }
    Ok(QcowInfo {
        format: format.ok_or("qemu-img info JSON missing format field")?,
        backing_filename,
        backing_filename_format,
        full_backing_filename,
    })
}

struct JsonCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonCursor<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, expected: u8) -> Result<(), String> {
        if self.next() == Some(expected) {
            Ok(())
        } else {
            Err(format!("expected '{}' in qemu-img info JSON", expected as char))
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut val = 0u16;
        for _ in 0..4 {
            let digit = match self.next() {
                Some(b @ b'0'..=b'9') => u16::from(b - b'0'),
                Some(b @ b'a'..=b'f') => u16::from(b - b'a' + 10),
                Some(b @ b'A'..=b'F') => u16::from(b - b'A' + 10),
                _ => return Err("invalid \\u escape in qemu-img info JSON".into()),
            };
            val = (val << 4) | digit;
        }
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while let Some(b) = self.next() {
            match b {
                b'"' => return Ok(out),
                b'\\' => match self.next() {
                    Some(b'"') => out.push('"'),
                    Some(b'\\') => out.push('\\'),
                    Some(b'/') => out.push('/'),
                    Some(b'b') => out.push('\u{0008}'),
                    Some(b'f') => out.push('\u{000c}'),
                    Some(b'n') => out.push('\n'),
                    Some(b'r') => out.push('\r'),
                    Some(b't') => out.push('\t'),
                    Some(b'u') => {
                        let code = self.parse_hex4()?;
                        let ch = if (0xD800..=0xDBFF).contains(&code) {
                            if self.next() != Some(b'\\') || self.next() != Some(b'u') {
                                return Err("unpaired UTF-16 surrogate in JSON".into());
                            }
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid UTF-16 low surrogate in JSON".into());
                            }
                            let combined =
                                0x10000 + ((u32::from(code - 0xD800) << 10) | u32::from(low - 0xDC00));
                            char::from_u32(combined).ok_or("invalid scalar in JSON")?
                        } else {
                            char::from_u32(u32::from(code)).ok_or("invalid scalar in JSON")?
                        };
                        out.push(ch);
                    }
                    _ => return Err("invalid escape sequence in qemu-img info JSON".into()),
                },
                0x00..=0x1f => return Err("unescaped control character in JSON string".into()),
                _ => {
                    let start = self.pos - 1;
                    if b < 0x80 {
                        out.push(b as char);
                    } else {
                        let rest = std::str::from_utf8(&self.bytes[start..])
                            .map_err(|_| "invalid UTF-8 in qemu-img info JSON")?;
                        let ch = rest.chars().next().ok_or("truncated UTF-8 in JSON")?;
                        out.push(ch);
                        self.pos = start + ch.len_utf8();
                    }
                }
            }
        }
        Err("unterminated string in qemu-img info JSON".into())
    }

    fn skip_value(&mut self) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => {
                let _ = self.parse_string()?;
                Ok(())
            }
            Some(b'{') => {
                self.next();
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.next();
                    return Ok(());
                }
                loop {
                    self.skip_ws();
                    let _ = self.parse_string()?;
                    self.skip_ws();
                    self.expect(b':')?;
                    self.skip_value()?;
                    self.skip_ws();
                    match self.next() {
                        Some(b',') => continue,
                        Some(b'}') => return Ok(()),
                        _ => return Err("malformed nested object in JSON".into()),
                    }
                }
            }
            Some(b'[') => {
                self.next();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.next();
                    return Ok(());
                }
                loop {
                    self.skip_value()?;
                    self.skip_ws();
                    match self.next() {
                        Some(b',') => continue,
                        Some(b']') => return Ok(()),
                        _ => return Err("malformed nested array in JSON".into()),
                    }
                }
            }
            Some(b't') if self.bytes[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Ok(())
            }
            Some(b'f') if self.bytes[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Ok(())
            }
            Some(b'n') if self.bytes[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Ok(())
            }
            Some(b'-' | b'0'..=b'9') => {
                while matches!(
                    self.peek(),
                    Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                ) {
                    self.pos += 1;
                }
                Ok(())
            }
            _ => Err("invalid value in qemu-img info JSON".into()),
        }
    }
}

#[cfg(test)]
pub(crate) mod test_helpers {
    use super::*;

    /// Build a deterministic POSIX USTAR archive for unit tests.
    pub(crate) fn build_ustar(entries: &[(&str, &str, u8, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for &(prefix, name, typeflag, content) in entries {
            let mut header = [0u8; TAR_BLOCK];
            assert!(name.len() <= 100);
            assert!(prefix.len() <= 155);
            header[..name.len()].copy_from_slice(name.as_bytes());
            header[100..108].copy_from_slice(b"0000644\0");
            header[108..116].copy_from_slice(b"0000000\0");
            header[116..124].copy_from_slice(b"0000000\0");
            let size = format!("{:011o}\0", content.len());
            header[124..136].copy_from_slice(size.as_bytes());
            header[136..148].copy_from_slice(b"00000000000\0");
            header[148..156].copy_from_slice(b"        ");
            header[156] = typeflag;
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            header[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
            write_checksum(&mut header);
            out.extend_from_slice(&header);
            out.extend_from_slice(content);
            let pad = (TAR_BLOCK - (content.len() % TAR_BLOCK)) % TAR_BLOCK;
            out.extend(std::iter::repeat_n(0u8, pad));
        }
        out.extend(std::iter::repeat_n(0u8, TAR_BLOCK * 2));
        out
    }

    pub(crate) fn write_checksum(header: &mut [u8; TAR_BLOCK]) {
        header[148..156].copy_from_slice(b"        ");
        let sum: u64 = header.iter().map(|&b| u64::from(b)).sum();
        let field = format!("{sum:06o}\0 ");
        header[148..156].copy_from_slice(field.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::test_helpers::{build_ustar, write_checksum};
    use super::*;
    use crate::guest::preflight;
    use std::collections::HashMap;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const REVISION: &str = "6845fdd1cad92717f6a03cf3975b16c3ec7727cd";
    const FEDORA_UUID: &str = "89f8a76e-bfd7-4e60-89f8-b1769a33429a";
    const FEDORA_SUBVOL: &str = "root";
    const FEDORA_CONSOLE: &str = "ttyS0,115200n8";
    const FEDORA_CMDLINE: &str = "root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a ro rootflags=subvol=root rhgb quiet console=ttyS0,115200n8\n";

    struct FakeInspector {
        entries: HashMap<PathBuf, QcowInfo>,
    }

    impl QcowInspector for FakeInspector {
        fn inspect(&self, path: &Path) -> Result<QcowInfo, String> {
            self.entries
                .get(path)
                .cloned()
                .ok_or_else(|| format!("unexpected inspect path: {}", path.display()))
        }
    }

    struct V2Fixture {
        root: PathBuf,
        plan_path: PathBuf,
        plan_sha: String,
        text: String,
        overlay_dir: PathBuf,
        overlay_path: PathBuf,
        base_path: PathBuf,
        base_inode: u64,
        uid: u32,
        bls: BlsExpectation,
    }

    impl V2Fixture {
        fn new(extra_inputs: &[(&str, &str, &[u8])]) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "mimoid-0455-guest-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&root).unwrap();
            let root = fs::canonicalize(&root).unwrap();

            let mut all_inputs: Vec<(&str, &str, &[u8])> =
                vec![("main", "Main.hs", b"main = print (42 :: Int)\n")];
            all_inputs.extend_from_slice(extra_inputs);

            let ref_closure = Self::write_closure(&root, "reference", &all_inputs);
            let mimoid_closure = Self::write_closure(&root, "mimoid", &all_inputs);

            let mut tar_entries = Vec::new();
            for &(_, rel, content) in &all_inputs {
                let (prefix, name) = split_for_ustar(rel);
                tar_entries.push((prefix, name, b'0', content));
            }
            let media_bytes = build_ustar(&tar_entries);

            let mut text = String::from("version\t2\nbackend\tlinux-selinux-cgroup2\narch\tx86_64\n");
            for role in V2_ROLES {
                let rel = match *role {
                    "reference-closure" => ref_closure.clone(),
                    "mimoid-closure" => mimoid_closure.clone(),
                    "kernel-cmdline" => {
                        fs::write(root.join(role), FEDORA_CMDLINE).unwrap();
                        (*role).to_owned()
                    }
                    "input-media" => {
                        fs::write(root.join(role), &media_bytes).unwrap();
                        (*role).to_owned()
                    }
                    other => {
                        fs::write(root.join(other), format!("pinned {other} fixture")).unwrap();
                        other.to_owned()
                    }
                };
                let pin = graph::sha256(&root.join(&rel)).unwrap();
                text.push_str(&format!("artifact\t{role}\t{rel}\t{pin}\n"));
            }
            let plan_path = root.join("approved-guest-v2.tsv");
            fs::write(&plan_path, &text).unwrap();
            let plan_sha = splice_manifest::sha256(text.as_bytes()).unwrap();

            let overlay_dir = root.join("trial-overlay");
            fs::create_dir(&overlay_dir).unwrap();
            fs::set_permissions(&overlay_dir, fs::Permissions::from_mode(0o700)).unwrap();
            let uid = fs::symlink_metadata(&overlay_dir).unwrap().uid();
            let overlay_path = overlay_dir.join(FIXED_OVERLAY_NAME);
            let base_path = fs::canonicalize(root.join("image")).unwrap();
            let base_inode = fs::symlink_metadata(&base_path).unwrap().ino();

            let bls = BlsExpectation {
                root_uuid: FEDORA_UUID.to_owned(),
                root_subvol: FEDORA_SUBVOL.to_owned(),
                console: FEDORA_CONSOLE.to_owned(),
                expected_args: FEDORA_CMDLINE
                    .strip_suffix('\n')
                    .unwrap()
                    .split(' ')
                    .map(str::to_owned)
                    .collect(),
            };

            Self {
                root,
                plan_path,
                plan_sha,
                text,
                overlay_dir,
                overlay_path,
                base_path,
                base_inode,
                uid,
                bls,
            }
        }

        fn write_closure(root: &Path, engine: &str, inputs: &[(&str, &str, &[u8])]) -> String {
            let dir = root.join(engine);
            fs::create_dir(&dir).unwrap();
            let compiler = dir.join("compiler");
            fs::write(&compiler, engine).unwrap();
            let compiler_sha = graph::sha256(&compiler).unwrap();
            let mut lock_text = format!(
                "version\t1\nroot\ttest\nnode\ttest\thaskell/parsec\t{REVISION}\tissue127\t*\n"
            );
            let mut closure_text = format!(
                "version\t1\nengine\t{engine}\nselection\thaskell/parsec\t{REVISION}\tissue127\tx86_64-unknown-linux-gnu\tdefault\n"
            );
            let mut input_lines = String::new();
            for &(id, rel, content) in inputs {
                let target = dir.join(rel);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).unwrap();
                }
                fs::write(&target, content).unwrap();
                let sha = graph::sha256(&target).unwrap();
                lock_text.push_str(&format!("input\ttest\tsource\t{rel}\t{sha}\n"));
                input_lines.push_str(&format!("input\t{id}\tsource\t{rel}\t{sha}\n"));
            }
            let lock = dir.join("lock.tsv");
            fs::write(&lock, lock_text).unwrap();
            let lock_sha = graph::sha256(&lock).unwrap();
            closure_text.push_str(&format!(
                "lock\tlock.tsv\t{lock_sha}\ntool\tcompiler\tv1\tfixture\tcompiler\t{compiler_sha}\tnative\n{input_lines}approval\tfixture\narg\tMain.hs\n"
            ));
            fs::write(dir.join("closure.tsv"), closure_text).unwrap();
            format!("{engine}/closure.tsv")
        }

        fn create_overlay_file(&self) {
            fs::write(&self.overlay_path, b"fake qcow2 overlay fixture").unwrap();
            fs::set_permissions(&self.overlay_path, fs::Permissions::from_mode(0o600)).unwrap();
        }

        fn overlay_spec(&self) -> OverlaySpec {
            OverlaySpec {
                plan_sha256: self.plan_sha.clone(),
                trial_id: "trial-001".to_owned(),
                dir: self.overlay_dir.clone(),
                expected_uid: self.uid,
                expected_base_inode: Some(self.base_inode),
            }
        }

        fn valid_inspector(&self) -> FakeInspector {
            let mut entries = HashMap::new();
            entries.insert(
                self.base_path.clone(),
                QcowInfo {
                    format: "qcow2".to_owned(),
                    backing_filename: None,
                    backing_filename_format: None,
                    full_backing_filename: None,
                },
            );
            entries.insert(
                self.overlay_path.clone(),
                QcowInfo {
                    format: "qcow2".to_owned(),
                    backing_filename: Some(self.base_path.to_string_lossy().into_owned()),
                    backing_filename_format: Some("qcow2".to_owned()),
                    full_backing_filename: Some(self.base_path.to_string_lossy().into_owned()),
                },
            );
            FakeInspector { entries }
        }

        fn change_plan(&self, text: &str) -> String {
            fs::write(&self.plan_path, text).unwrap();
            splice_manifest::sha256(text.as_bytes()).unwrap()
        }

        fn repin_artifact(&self, role: &str, bytes: &[u8]) -> String {
            let path = self.root.join(role);
            fs::write(&path, bytes).unwrap();
            let new_sha = splice_manifest::sha256(bytes).unwrap();
            let new_text: String = self
                .text
                .lines()
                .map(|line| {
                    if line.starts_with(&format!("artifact\t{role}\t")) {
                        let fields: Vec<_> = line.split('\t').collect();
                        format!("artifact\t{}\t{}\t{new_sha}\n", fields[1], fields[2])
                    } else {
                        format!("{line}\n")
                    }
                })
                .collect();
            self.change_plan(&new_text)
        }
    }

    impl Drop for V2Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn split_for_ustar(rel: &str) -> (&str, &str) {
        if rel.len() <= 100 {
            ("", rel)
        } else {
            let limit = rel.len().min(156);
            let idx = rel[..limit].rfind('/').expect("prefix split slash");
            (&rel[..idx], &rel[idx + 1..])
        }
    }

    #[test]
    fn root_adr0455_a1_checks_approved_boot_materials() {
        let fx = V2Fixture::new(&[]);
        let plan = preflight(&fx.plan_path, &fx.plan_sha).unwrap();
        assert_eq!(plan.version, 2);
        assert_eq!(plan.arch, "x86_64");
        assert_eq!(plan.artifacts.len(), V2_ROLES.len());
        assert_ne!(plan.artifacts["launcher"].path, plan.artifacts["qemu"].path);
        assert!(
            plan.require_launch()
                .unwrap_err()
                .starts_with("isolation-unsupported:")
        );

        // Missing required v2 roles must fail even when the plan SHA-256 is approved.
        for missing in ["initramfs", "input-media", "launcher", "qemu", "qemu-img"] {
            let text = fx
                .text
                .lines()
                .filter(|line| !line.starts_with(&format!("artifact\t{missing}\t")))
                .collect::<Vec<_>>()
                .join("\n");
            let sha = fx.change_plan(&text);
            let err = preflight(&fx.plan_path, &sha).unwrap_err();
            assert!(err.contains(&format!("missing {missing}")), "{missing}: {err}");
        }

        // Aliasing launcher to qemu must be rejected.
        let aliased = fx.text.replace("artifact\tqemu\tqemu\t", "artifact\tqemu\tlauncher\t");
        let aliased_fields: String = aliased
            .lines()
            .map(|line| {
                if line.starts_with("artifact\tqemu\tlauncher\t") {
                    let pin = graph::sha256(&fx.root.join("launcher")).unwrap();
                    format!("artifact\tqemu\tlauncher\t{pin}\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        let sha = fx.change_plan(&aliased_fields);
        let err = preflight(&fx.plan_path, &sha).unwrap_err();
        assert!(err.contains("aliased"), "{err}");

        // Restore plan and swap an artifact from another plan (SHA-256 mismatch).
        fs::write(&fx.plan_path, &fx.text).unwrap();
        fs::write(fx.root.join("initramfs"), b"swapped initramfs").unwrap();
        let err = preflight(&fx.plan_path, &fx.plan_sha).unwrap_err();
        assert!(err.contains("initramfs: SHA-256 mismatch"), "{err}");

        // Restore initramfs and reject unapproved plan SHA-256.
        fs::write(fx.root.join("initramfs"), "pinned initramfs fixture").unwrap();
        let wrong_sha = "0".repeat(64);
        assert!(
            preflight(&fx.plan_path, &wrong_sha)
                .unwrap_err()
                .contains("plan SHA-256 is not approved")
        );

        // Version 2 plan with a different SHA rejected by build_static_boot_config.
        fx.create_overlay_file();
        let err = build_static_boot_config(
            &plan,
            &wrong_sha,
            &fx.bls,
            &fx.overlay_spec(),
            &[],
            &fx.valid_inspector(),
        )
        .unwrap_err();
        assert!(err.contains("plan SHA-256 mismatch"), "{err}");

        // Version 1 plan cannot be used directly for version 2 boot configuration.
        let v1_plan = GuestPlan {
            version: 1,
            arch: plan.arch.clone(),
            sha256: plan.sha256.clone(),
            artifacts: BTreeMap::new(),
            kernel_cmdline: None,
        };
        let err = build_static_boot_config(
            &v1_plan,
            &fx.plan_sha,
            &fx.bls,
            &fx.overlay_spec(),
            &[],
            &fx.valid_inspector(),
        )
        .unwrap_err();
        assert!(err.contains("version 2 guest plan is required"), "{err}");

        // Version 1 plan must reject version 2-only roles even when approved.
        let mut v1_with_initramfs = String::from("version\t1\nbackend\tlinux-selinux-cgroup2\narch\tx86_64\n");
        for line in fx.text.lines() {
            if line.starts_with("artifact\t")
                && !line.starts_with("artifact\tqemu\t")
                && !line.starts_with("artifact\tqemu-img\t")
                && !line.starts_with("artifact\tkernel-cmdline\t")
                && !line.starts_with("artifact\tinput-media\t")
            {
                v1_with_initramfs.push_str(line);
                v1_with_initramfs.push('\n');
            }
        }
        let v1_bad_sha = fx.change_plan(&v1_with_initramfs);
        let err = preflight(&fx.plan_path, &v1_bad_sha).unwrap_err();
        assert!(err.contains("invalid guest plan record"), "{err}");
    }

    #[test]
    fn root_adr0455_a2_checks_readonly_media_and_private_overlay() {
        // Construct a full-width prefix (155 bytes) + full-width name (100 bytes) with no NULs.
        let full_prefix = format!("p/{}", "a".repeat(153));
        assert_eq!(full_prefix.len(), 155);
        let full_name = format!("{}.scala", "b".repeat(94));
        assert_eq!(full_name.len(), 100);
        let long_rel = format!("{full_prefix}/{full_name}");

        let circe_rel = "circe/src/main/scala-2.13+/io/circe/Compat.scala";
        let fx = V2Fixture::new(&[
            ("circe", circe_rel, b"object Compat\n"),
            ("long", &long_rel, b"object LongPath\n"),
        ]);
        let base_before = graph::sha256(&fx.base_path).unwrap();

        // Positive control for fresh target check, USTAR full-width parsing, Circe '+', and overlay.
        assert_eq!(
            ensure_fresh_overlay_target(&fx.overlay_dir, fx.uid).unwrap(),
            fx.overlay_path
        );
        let plan = preflight(&fx.plan_path, &fx.plan_sha).unwrap();
        fx.create_overlay_file();
        let config = build_static_boot_config(
            &plan,
            &fx.plan_sha,
            &fx.bls,
            &fx.overlay_spec(),
            &[],
            &fx.valid_inspector(),
        )
        .unwrap();
        assert!(
            config
                .argv
                .iter()
                .any(|arg| arg.ends_with(",format=raw,readonly=on,if=virtio"))
        );
        assert!(
            config
                .argv
                .iter()
                .any(|arg| arg.ends_with(",format=qcow2,if=virtio"))
        );
        assert_eq!(graph::sha256(&fx.base_path).unwrap(), base_before);
        assert!(
            plan.require_launch()
                .unwrap_err()
                .starts_with("isolation-unsupported:")
        );

        // Pre-existing overlay must be rejected.
        assert!(
            ensure_fresh_overlay_target(&fx.overlay_dir, fx.uid)
                .unwrap_err()
                .contains("already exists")
        );

        // USTAR negative controls: trailing non-zero bytes after NUL in name & prefix.
        let mut bad_name_tar = build_ustar(&[("", "Main.hs", b'0', b"ok")]);
        bad_name_tar[99] = b'X';
        write_checksum((&mut bad_name_tar[..TAR_BLOCK]).try_into().unwrap());
        assert!(
            parse_ustar_media(&bad_name_tar)
                .unwrap_err()
                .contains("non-zero trailing bytes after NUL in USTAR name")
        );

        let mut bad_prefix_tar = build_ustar(&[("src", "Main.hs", b'0', b"ok")]);
        bad_prefix_tar[499] = b'Z';
        write_checksum((&mut bad_prefix_tar[..TAR_BLOCK]).try_into().unwrap());
        assert!(
            parse_ustar_media(&bad_prefix_tar)
                .unwrap_err()
                .contains("non-zero trailing bytes after NUL in USTAR prefix")
        );

        // Invalid path components, duplicate entry, and non-regular symlink entry.
        for bad_name in ["", ".", "..", "a//b", "/abs", "a/b/", "bad space.hs", "a$b.hs"] {
            let tar = build_ustar(&[("", bad_name, b'0', b"ok")]);
            assert!(parse_ustar_media(&tar).is_err(), "accepted {bad_name:?}");
        }
        let dup_tar = build_ustar(&[
            ("", "Main.hs", b'0', b"ok"),
            ("", "Main.hs", b'0', b"ok"),
        ]);
        assert!(
            parse_ustar_media(&dup_tar)
                .unwrap_err()
                .contains("duplicate or aliased")
        );
        let sym_tar = build_ustar(&[("", "link.hs", b'2', b"")]);
        assert!(
            parse_ustar_media(&sym_tar)
                .unwrap_err()
                .contains("non-regular entry")
        );

        // Media vs closure mismatch: missing file, extra file, different content.
        let ref_norm = "input\tmain\tsource\tMain.hs\t".to_owned()
            + &splice_manifest::sha256(b"main = print (42 :: Int)\n").unwrap()
            + "\n";
        let extra_tar = build_ustar(&[
            ("", "Main.hs", b'0', b"main = print (42 :: Int)\n"),
            ("", "Extra.hs", b'0', b"extra"),
        ]);
        let extra_path = fx.root.join("extra.tar");
        fs::write(&extra_path, &extra_tar).unwrap();
        let extra_sha = splice_manifest::sha256(&extra_tar).unwrap();
        assert!(
            verify_input_media_against_closures(&extra_path, &extra_sha, &ref_norm, &ref_norm)
                .unwrap_err()
                .contains("unexpected file: Extra.hs")
        );

        let wrong_content_tar = build_ustar(&[("", "Main.hs", b'0', b"tampered")]);
        let wrong_path = fx.root.join("wrong.tar");
        fs::write(&wrong_path, &wrong_content_tar).unwrap();
        let wrong_sha = splice_manifest::sha256(&wrong_content_tar).unwrap();
        assert!(
            verify_input_media_against_closures(&wrong_path, &wrong_sha, &ref_norm, &ref_norm)
                .unwrap_err()
                .contains("content mismatch")
        );

        let empty_tar = build_ustar(&[]);
        let empty_path = fx.root.join("empty.tar");
        fs::write(&empty_path, &empty_tar).unwrap();
        let empty_sha = splice_manifest::sha256(&empty_tar).unwrap();
        assert!(
            verify_input_media_against_closures(&empty_path, &empty_sha, &ref_norm, &ref_norm)
                .unwrap_err()
                .contains("missing pinned file: Main.hs")
        );

        // Overlay negative controls: wrong backing path, wrong backing format, base with backing.
        let mut wrong_backing = fx.valid_inspector();
        wrong_backing.entries.get_mut(&fx.overlay_path).unwrap().backing_filename =
            Some("/other/base.qcow2".to_owned());
        assert!(
            verify_created_overlay(&fx.overlay_spec(), &fx.base_path, &plan.artifacts["image"].sha256, &wrong_backing)
                .unwrap_err()
                .contains("backing path mismatch")
        );

        let mut wrong_backing_fmt = fx.valid_inspector();
        wrong_backing_fmt
            .entries
            .get_mut(&fx.overlay_path)
            .unwrap()
            .backing_filename_format = Some("raw".to_owned());
        assert!(
            verify_created_overlay(&fx.overlay_spec(), &fx.base_path, &plan.artifacts["image"].sha256, &wrong_backing_fmt)
                .unwrap_err()
                .contains("backing format must be qcow2")
        );

        let mut base_with_backing = fx.valid_inspector();
        base_with_backing
            .entries
            .get_mut(&fx.base_path)
            .unwrap()
            .backing_filename = Some("/external/parent.qcow2".to_owned());
        assert!(
            verify_created_overlay(&fx.overlay_spec(), &fx.base_path, &plan.artifacts["image"].sha256, &base_with_backing)
                .unwrap_err()
                .contains("must not have an external backing")
        );

        // Owner UID mismatch.
        let mut wrong_uid_spec = fx.overlay_spec();
        wrong_uid_spec.expected_uid = fx.uid.wrapping_add(1);
        assert!(
            verify_created_overlay(&wrong_uid_spec, &fx.base_path, &plan.artifacts["image"].sha256, &fx.valid_inspector())
                .unwrap_err()
                .contains("owner UID mismatch")
        );

        // Mode 0755 directory must be rejected.
        fs::set_permissions(&fx.overlay_dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            verify_created_overlay(&fx.overlay_spec(), &fx.base_path, &plan.artifacts["image"].sha256, &fx.valid_inspector())
                .unwrap_err()
                .contains("must have mode 0700")
        );
        fs::set_permissions(&fx.overlay_dir, fs::Permissions::from_mode(0o700)).unwrap();

        // Extra file inside overlay directory must be rejected.
        let stray = fx.overlay_dir.join("stray");
        fs::write(&stray, b"x").unwrap();
        assert!(
            verify_created_overlay(&fx.overlay_spec(), &fx.base_path, &plan.artifacts["image"].sha256, &fx.valid_inspector())
                .unwrap_err()
                .contains("must contain only overlay.qcow2")
        );
        fs::remove_file(stray).unwrap();

        // Symlink overlay must be rejected.
        fs::remove_file(&fx.overlay_path).unwrap();
        std::os::unix::fs::symlink(&fx.base_path, &fx.overlay_path).unwrap();
        assert!(
            verify_created_overlay(&fx.overlay_spec(), &fx.base_path, &plan.artifacts["image"].sha256, &fx.valid_inspector())
                .unwrap_err()
                .contains("symlink")
        );

        // Parse real-shaped qemu-img info JSON output including nested objects.
        let sample_json = r#"{
            "virtual-size": 1048576,
            "filename": "/tmp/overlay.qcow2",
            "format": "qcow2",
            "backing-filename": "/tmp/base.qcow2",
            "backing-filename-format": "qcow2",
            "full-backing-filename": "/tmp/base.qcow2",
            "format-specific": {
                "type": "qcow2",
                "data": {"compat": "1.1", "lazy-refcounts": false, "corrupt": false}
            },
            "dirty-flag": false
        }"#;
        let parsed = parse_qemu_img_info_json(sample_json).unwrap();
        assert_eq!(parsed.format, "qcow2");
        assert_eq!(parsed.backing_filename.as_deref(), Some("/tmp/base.qcow2"));
        assert_eq!(parsed.backing_filename_format.as_deref(), Some("qcow2"));
        assert_eq!(
            parsed.full_backing_filename.as_deref(),
            Some("/tmp/base.qcow2")
        );

        // PinnedQemuImg must verify SHA-256 before executing any binary.
        let pinned_img = PinnedQemuImg {
            binary: fx.root.join("qemu-img"),
            sha256: "0".repeat(64),
        };
        assert!(
            pinned_img
                .inspect(&fx.base_path)
                .unwrap_err()
                .contains("pinned qemu-img: SHA-256 mismatch")
        );
    }

    #[test]
    fn root_adr0455_a3_binds_bls_kernel_cmdline() {
        let fx = V2Fixture::new(&[]);
        fx.create_overlay_file();
        let plan = preflight(&fx.plan_path, &fx.plan_sha).unwrap();
        let config = build_static_boot_config(
            &plan,
            &fx.plan_sha,
            &fx.bls,
            &fx.overlay_spec(),
            &[],
            &fx.valid_inspector(),
        )
        .unwrap();

        let expected_line = FEDORA_CMDLINE.strip_suffix('\n').unwrap();
        let append_hits: Vec<usize> = config
            .argv
            .iter()
            .enumerate()
            .filter_map(|(idx, arg)| (arg == "-append").then_some(idx))
            .collect();
        assert_eq!(append_hits.len(), 1);
        assert_eq!(config.argv[append_hits[0] + 1].as_bytes(), expected_line.as_bytes());
        assert_eq!(config.argv[append_hits[0] + 1].split(' ').count(), 6);

        // Extra -append override or arbitrary QEMU args must be rejected.
        assert!(
            build_static_boot_config(
                &plan,
                &fx.plan_sha,
                &fx.bls,
                &fx.overlay_spec(),
                &["-append", "init=/bin/sh"],
                &fx.valid_inspector(),
            )
            .unwrap_err()
            .contains("duplicate -append override")
        );
        assert!(
            build_static_boot_config(
                &plan,
                &fx.plan_sha,
                &fx.bls,
                &fx.overlay_spec(),
                &["-append=init=/bin/sh"],
                &fx.valid_inspector(),
            )
            .unwrap_err()
            .contains("duplicate -append override")
        );
        assert!(
            build_static_boot_config(
                &plan,
                &fx.plan_sha,
                &fx.bls,
                &fx.overlay_spec(),
                &["-m", "512"],
                &fx.valid_inspector(),
            )
            .unwrap_err()
            .contains("arbitrary QEMU arguments")
        );

        // Plan omitting kernel-cmdline must fail even when plan SHA-256 is approved.
        let without_cmdline = fx
            .text
            .lines()
            .filter(|line| !line.starts_with("artifact\tkernel-cmdline\t"))
            .collect::<Vec<_>>()
            .join("\n");
        let sha = fx.change_plan(&without_cmdline);
        assert!(
            preflight(&fx.plan_path, &sha)
                .unwrap_err()
                .contains("missing kernel-cmdline")
        );

        // Format rejections.
        for bad in [
            b"" as &[u8],
            b"root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a",
            b"root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a\n\n",
            b"root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a\r\n",
            b"root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a\tquiet\n",
            b"root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a  quiet\n",
            b" root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a\n",
            b"root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a $EXTRA\n",
            b"root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a \xff\n",
        ] {
            assert!(parse_kernel_cmdline(bad).is_err(), "accepted {bad:?}");
        }

        // Approved plans with altered UUID, subvolume, console, order, or extra default must fail.
        for (altered, expected_err) in [
            (
                FEDORA_CMDLINE.replace(FEDORA_UUID, "00000000-0000-0000-0000-000000000000"),
                "root UUID mismatch",
            ),
            (
                FEDORA_CMDLINE.replace("subvol=root", "subvol=other"),
                "root subvolume mismatch",
            ),
            (
                FEDORA_CMDLINE.replace(FEDORA_CONSOLE, "ttyS1,115200n8"),
                "console mismatch",
            ),
            (
                "ro root=UUID=89f8a76e-bfd7-4e60-89f8-b1769a33429a rootflags=subvol=root rhgb quiet console=ttyS0,115200n8\n"
                    .to_owned(),
                "arguments or order mismatch",
            ),
            (
                FEDORA_CMDLINE.replace('\n', " nokaslr\n"),
                "arguments or order mismatch",
            ),
        ] {
            let new_sha = fx.repin_artifact("kernel-cmdline", altered.as_bytes());
            let altered_plan = preflight(&fx.plan_path, &new_sha).unwrap();
            let mut altered_overlay = fx.overlay_spec();
            altered_overlay.plan_sha256 = new_sha.clone();
            let err = build_static_boot_config(
                &altered_plan,
                &new_sha,
                &fx.bls,
                &altered_overlay,
                &[],
                &fx.valid_inspector(),
            )
            .unwrap_err();
            assert!(err.contains(expected_err), "{altered}: {err}");
        }

        // Unpinned alteration of kernel-cmdline after approval must fail SHA-256 verification.
        let _ = fx.change_plan(&fx.text);
        fs::write(
            fx.root.join("kernel-cmdline"),
            FEDORA_CMDLINE.replace(FEDORA_UUID, "00000000-0000-0000-0000-000000000000"),
        )
        .unwrap();
        assert!(
            preflight(&fx.plan_path, &fx.plan_sha)
                .unwrap_err()
                .contains("kernel-cmdline: SHA-256 mismatch")
        );
    }
}
