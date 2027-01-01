//! Fail-closed launcher for an approved upstream operation.
//!
//! Approvals are a separate, operator-supplied TSV. They are not resolved from
//! the upstream project. Version 1 supports exactly one invocation:
//! `version 1`, one `exec ABSOLUTE_PATH SHA256` for the main tool, optional
//! `child`, `runtime` (a loadable library), or `read` (data only) records
//! with an absolute path and SHA256, then ordered
//! `arg VALUE` entries and `env NAME VALUE` entries. Fields are tab-separated.
//! Trusted host-managed stages add `id ID` and `allow-invocation ID SHA256`
//! to the parent approval. The child adds `id ID`, `parent ID`, canonical
//! `cwd PATH`, `argv0 VALUE`, and `launch broker-exec`.

use crate::graph::verify_digest;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

#[derive(Debug, Default)]
struct Approval {
    executable: Option<PathBuf>,
    id: Option<String>,
    parent: Option<String>,
    allowed_invocations: BTreeMap<String, String>,
    cwd: Option<PathBuf>,
    argv0: Option<OsString>,
    launch: Option<Launch>,
    children: BTreeSet<PathBuf>,
    inputs: BTreeSet<PathBuf>,
    runtime: BTreeSet<PathBuf>,
    args: Vec<OsString>,
    env: BTreeMap<OsString, OsString>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Launch {
    BrokerExec,
    PosixSpawn,
}

/// A request assembled by the trusted host workflow. It is never accepted
/// directly from an upstream process or an upstream build definition.
pub(crate) struct ChildInvocation {
    pub(crate) id: String,
    pub(crate) executable: PathBuf,
    pub(crate) argv0: OsString,
    pub(crate) args: Vec<OsString>,
    pub(crate) cwd: PathBuf,
    pub(crate) env: Vec<(OsString, OsString)>,
    pub(crate) launch: Launch,
}

fn canonical_absolute(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!(
            "approval path must be absolute: {}",
            path.display()
        ));
    }
    fs::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn file(path: &Path, digest: &str) -> Result<PathBuf, String> {
    let real = canonical_absolute(path)?;
    if !real.is_file() {
        return Err(format!("approved input is not a file: {}", real.display()));
    }
    verify_digest(&real, digest)?;
    Ok(real)
}

fn load(path: &Path) -> Result<Approval, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut lines = text.lines().enumerate();
    if lines.next().map(|(_, line)| line) != Some("version\t1") {
        return Err("expected isolation approval version 1".into());
    }
    let mut approval = Approval::default();
    for (index, line) in lines {
        let line_no = index + 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<_> = line.split('\t').collect();
        if fields
            .iter()
            .any(|field| field.chars().any(char::is_control))
        {
            return Err(format!(
                "control character in isolation approval line {line_no}"
            ));
        }
        match fields.as_slice() {
            ["id", id] if !id.is_empty() && approval.id.is_none() => {
                approval.id = Some((*id).into());
            }
            ["parent", id] if !id.is_empty() && approval.parent.is_none() => {
                approval.parent = Some((*id).into());
            }
            ["allow-invocation", id, digest]
                if !id.is_empty() && crate::graph::is_sha256(digest) =>
            {
                if approval
                    .allowed_invocations
                    .insert((*id).into(), (*digest).into())
                    .is_some()
                {
                    return Err(format!("duplicate allowed invocation {id}"));
                }
            }
            ["cwd", path] if approval.cwd.is_none() => {
                approval.cwd = Some(canonical_absolute(Path::new(path))?);
            }
            ["argv0", value] if approval.argv0.is_none() => {
                approval.argv0 = Some((*value).into());
            }
            ["launch", mode] if approval.launch.is_none() => {
                approval.launch = Some(match *mode {
                    "broker-exec" => Launch::BrokerExec,
                    "posix-spawn" => Launch::PosixSpawn,
                    _ => return Err(format!("unsupported launch mode {mode}")),
                });
            }
            ["exec", path, digest] if approval.executable.is_none() => {
                approval.executable = Some(file(Path::new(path), digest)?);
            }
            ["child", path, digest] => {
                approval.children.insert(file(Path::new(path), digest)?);
            }
            ["runtime", path, digest] => {
                approval.runtime.insert(file(Path::new(path), digest)?);
            }
            ["read", path, digest] => {
                approval.inputs.insert(file(Path::new(path), digest)?);
            }
            ["arg", arg] => approval.args.push((*arg).into()),
            ["env", name, value] if !name.is_empty() && !name.contains('=') => {
                if approval
                    .env
                    .insert((*name).into(), (*value).into())
                    .is_some()
                {
                    return Err(format!("duplicate approved environment variable {name}"));
                }
            }
            _ => return Err(format!("invalid isolation approval line {line_no}")),
        }
    }
    if approval.executable.is_none() {
        return Err("isolation approval has no executable".into());
    }
    Ok(approval)
}

fn validate(
    approval: &Approval,
    executable: &Path,
    args: &[OsString],
    readable: &[PathBuf],
    env: &[(OsString, OsString)],
) -> Result<(), String> {
    if approval.executable.as_deref() != Some(executable) {
        return Err(format!("executable not approved: {}", executable.display()));
    }
    if approval.args != args {
        return Err("argument list does not match isolation approval".into());
    }
    let requested_env: BTreeMap<_, _> = env.iter().cloned().collect();
    if requested_env.len() != env.len() || approval.env != requested_env {
        return Err("environment does not match isolation approval".into());
    }
    for path in readable {
        let real = canonical_absolute(path)?;
        if !approval.inputs.contains(&real) {
            return Err(format!("input not approved: {}", real.display()));
        }
    }
    Ok(())
}

fn reject_legacy(approval: &Approval) -> Result<(), String> {
    if !approval.children.is_empty() {
        return Err("legacy child executable approval does not enforce argv; use a trusted host-managed invocation".into());
    }
    Ok(())
}

fn validate_root(approval: &Approval) -> Result<(), String> {
    reject_legacy(approval)?;
    if approval.parent.is_some() || approval.launch.is_some() {
        return Err("child approval requires an authorized parent invocation".into());
    }
    Ok(())
}

fn approval_outside_work(approval: &Path, work: &Path) -> Result<PathBuf, String> {
    let approval =
        fs::canonicalize(approval).map_err(|error| format!("{}: {error}", approval.display()))?;
    let work = canonical_absolute(work)?;
    if approval.starts_with(&work) {
        return Err("approval file is inside writable work directory".into());
    }
    Ok(approval)
}

/// Execute a statically authorized child operation of the trusted host workflow.
/// The host, not a sandboxed executable, selects the parent and child approvals.
/// This backend does not intercept direct exec or posix_spawn from upstream code.
pub(crate) fn run_child_approved(
    parent_approval: &Path,
    child_approval: &Path,
    work: &Path,
    readable: &[PathBuf],
    timeout: Duration,
    requested: &ChildInvocation,
) -> Result<Output, String> {
    let parent_path = approval_outside_work(parent_approval, work)?;
    let child_path = approval_outside_work(child_approval, work)?;
    let parent = load(&parent_path)?;
    reject_legacy(&parent)?;
    let parent_id = parent
        .id
        .as_deref()
        .ok_or("parent approval has no authorization ID")?;
    let digest = parent
        .allowed_invocations
        .get(&requested.id)
        .ok_or("child invocation not authorized by parent")?;
    verify_digest(&child_path, digest)?;
    let child = load(&child_path)?;
    reject_legacy(&child)?;
    if child.id.as_deref() != Some(requested.id.as_str())
        || child.parent.as_deref() != Some(parent_id)
        || child.id == parent.id
    {
        return Err("child authorization ID or parent does not match".into());
    }
    if child.launch != Some(requested.launch) {
        return Err("requested launch mode does not match child approval".into());
    }
    if requested.launch == Launch::PosixSpawn {
        return Err("posix_spawn is unavailable: the backend cannot enforce approved spawn attributes and file actions".into());
    }
    let executable = canonical_absolute(&requested.executable)?;
    validate(
        &child,
        &executable,
        &requested.args,
        readable,
        &requested.env,
    )?;
    let cwd = canonical_absolute(work)?;
    if child.cwd.as_deref() != Some(cwd.as_path()) || canonical_absolute(&requested.cwd)? != cwd {
        return Err("requested working directory does not match child approval".into());
    }
    if child.argv0.as_deref() != Some(requested.argv0.as_os_str())
        || requested.argv0 != executable.as_os_str()
    {
        return Err("argv[0] must match the approved canonical executable path".into());
    }
    if timeout.is_zero() {
        return Err("isolated execution requires a positive time limit".into());
    }
    platform::run(&child, &executable, &cwd, timeout)
}

/// Execute only a pinned, separately approved invocation. Upstream code
/// cannot create child processes in the qualifying backend.
pub(crate) fn run(
    executable: &Path,
    args: &[OsString],
    cwd: &Path,
    readable: &[PathBuf],
    env: &[(OsString, OsString)],
    timeout: Duration,
    approval: &Path,
) -> Result<Output, String> {
    let approval = load(&approval_outside_work(approval, cwd)?)?;
    validate_root(&approval)?;
    let executable = canonical_absolute(executable)?;
    validate(&approval, &executable, args, readable, env)?;
    if timeout.is_zero() {
        return Err("isolated execution requires a positive time limit".into());
    }
    platform::run(&approval, &executable, cwd, timeout)
}

pub(crate) fn run_approved(
    approval: &Path,
    work: &Path,
    readable: &[PathBuf],
    timeout: Duration,
) -> Result<Output, String> {
    let approval = load(&approval_outside_work(approval, work)?)?;
    validate_root(&approval)?;
    let executable = approval.executable.as_deref().ok_or("missing executable")?;
    let environment: Vec<_> = approval
        .env
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    validate(
        &approval,
        executable,
        &approval.args,
        readable,
        &environment,
    )?;
    if timeout.is_zero() {
        return Err("isolated execution requires a positive time limit".into());
    }
    platform::run(&approval, executable, work, timeout)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::io::{self, Read};
    use std::os::unix::{fs::PermissionsExt, process::CommandExt};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::thread;
    use std::time::Instant;

    const SANDBOX: &str = "/usr/bin/sandbox-exec";

    fn quoted(path: &Path) -> Result<String, String> {
        let text = path.to_str().ok_or("isolation paths must be UTF-8")?;
        if text.chars().any(char::is_control) {
            return Err("isolation paths cannot contain control characters".into());
        }
        Ok(format!(
            "\"{}\"",
            text.replace('\\', "\\\\").replace('"', "\\\"")
        ))
    }

    fn sandbox_profile(approval: &Approval, cwd: &Path) -> Result<String, String> {
        let work = quoted(cwd)?;
        // Darwin process startup reads the root directory itself. A literal
        // filter leaves all files beneath it governed by the rules below.
        // sysconf(_SC_PAGESIZE) uses the exact compatibility sysctl below.
        // Rust needs its result to map the main thread stack guard.
        let mut profile = format!(
            "(version 1)\n(deny default)\n(deny network*)\n\
             (allow file-read-data (literal \"/\"))\n\
             (allow sysctl-read (sysctl-name \"hw.pagesize_compat\"))\n\
             (allow file-read* file-write* (subpath {work}))\n"
        );
        // A spawned program can otherwise request a new process group as part of
        // posix_spawn, without issuing a separate setpgid or setsid syscall.
        profile.push_str(
            "(deny syscall-unix (syscall-number SYS_setsid) (syscall-number SYS_setpgid) \
             (syscall-number SYS_posix_spawn))\n",
        );
        profile.push_str(if cfg!(test) && !approval.children.is_empty() {
            "(allow process-fork)\n"
        } else {
            "(deny process-fork)\n"
        });
        for path in approval
            .executable
            .iter()
            .chain(approval.children.iter().filter(|_| cfg!(test)))
            .chain(&approval.runtime)
            .chain(&approval.inputs)
        {
            if path.starts_with(cwd) {
                return Err(format!(
                    "approved file is inside writable work directory: {}",
                    path.display()
                ));
            }
            profile.push_str(&format!("(allow file-read* (literal {}))\n", quoted(path)?));
            for ancestor in path.ancestors().skip(1) {
                profile.push_str(&format!(
                    "(allow file-read-metadata (literal {}))\n",
                    quoted(ancestor)?
                ));
            }
        }
        for path in approval
            .executable
            .iter()
            .chain(approval.children.iter().filter(|_| cfg!(test)))
            .chain(&approval.runtime)
        {
            profile.push_str(&format!(
                "(allow file-map-executable (literal {}))\n",
                quoted(path)?
            ));
        }
        for path in approval
            .executable
            .iter()
            .chain(approval.children.iter().filter(|_| cfg!(test)))
        {
            profile.push_str(&format!(
                "(allow process-exec (literal {}))\n",
                quoted(path)?
            ));
        }
        Ok(profile)
    }

    fn private_working_directory(cwd: &Path) -> Result<PathBuf, String> {
        let real = canonical_absolute(cwd)?;
        let meta =
            fs::symlink_metadata(cwd).map_err(|error| format!("{}: {error}", cwd.display()))?;
        if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
            return Err(format!("work directory is not private: {}", cwd.display()));
        }
        Ok(real)
    }

    fn capture(stream: impl Read) -> io::Result<Vec<u8>> {
        const LIMIT: u64 = 8 * 1024 * 1024;
        let mut stream = stream.take(LIMIT + 1);
        let mut data = Vec::new();
        stream.read_to_end(&mut data)?;
        if data.len() as u64 > LIMIT {
            // Keep draining so hitting the capture limit cannot block the child.
            io::copy(&mut stream.into_inner(), &mut io::sink())?;
            return Err(io::Error::other("isolated output exceeded capture limit"));
        }
        Ok(data)
    }

    // Darwin sys/signal.h and sys/wait.h. WNOWAIT leaves the group leader
    // waitable so its PID cannot be reused before we signal the group.
    #[repr(C)]
    #[derive(Default)]
    struct SignalInfo {
        signo: i32,
        errno: i32,
        code: i32,
        pid: i32,
        uid: u32,
        status: i32,
        addr: usize,
        value: usize,
        band: std::ffi::c_long,
        padding: [std::ffi::c_ulong; 7],
    }

    unsafe extern "C" {
        fn waitid(kind: i32, id: u32, info: *mut SignalInfo, options: i32) -> i32;
        fn kill(pid: i32, signal: i32) -> i32;
    }

    #[link(name = "proc")]
    unsafe extern "C" {
        fn proc_listpids(kind: u32, group: u32, buffer: *mut i32, size: i32) -> i32;
    }

    fn only_leader_remains(group: i32) -> bool {
        const PROC_PGRP_ONLY: u32 = 2;
        let mut pids = [0; 2];
        // SAFETY: the buffer holds two Darwin pid_t values. Two returned
        // entries suffice to tell a sole leader from a larger group.
        let count = unsafe {
            proc_listpids(
                PROC_PGRP_ONLY,
                group as u32,
                pids.as_mut_ptr(),
                std::mem::size_of_val(&pids) as i32,
            )
        };
        count as usize == std::mem::size_of::<i32>() && pids[0] == group
    }

    fn leader_exited(pid: u32) -> io::Result<bool> {
        const P_PID: i32 = 1;
        const WNOHANG: i32 = 0x01;
        const WEXITED: i32 = 0x04;
        const WNOWAIT: i32 = 0x20;
        let mut info = SignalInfo::default();
        // SAFETY: info points to a writable Darwin siginfo_t for the live child.
        let result = unsafe { waitid(P_PID, pid, &mut info, WNOHANG | WEXITED | WNOWAIT) };
        if result == 0 {
            Ok(info.pid != 0)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn signal_group(group: i32, signal: i32) -> io::Result<()> {
        const ESRCH: i32 = 3;
        // SAFETY: the positive group ID is the un-reaped leader PID, never the
        // caller's process group. A negative argument addresses only this group.
        debug_assert!(group > 1);
        let result = unsafe { kill(-group, signal) };
        if result == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ESRCH) {
            Ok(())
        } else {
            Err(error)
        }
    }

    fn wait_for_group(
        child: &mut Child,
        started: Instant,
        timeout: Duration,
    ) -> Result<ExitStatus, String> {
        const SIGSTOP: i32 = 17;
        const SIGKILL: i32 = 9;
        let group = child.id() as i32;
        let completed = loop {
            match leader_exited(child.id()) {
                Ok(true) => break Ok(()),
                Ok(false) if started.elapsed() < timeout => {
                    let remaining = timeout.saturating_sub(started.elapsed());
                    thread::sleep(Duration::from_millis(10).min(remaining));
                }
                Ok(false) => break Err(format!("isolated execution timed out after {timeout:?}")),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => break Err(format!("isolated execution: {error}")),
            }
        };
        // Darwin may reject a group signal when only the waitable leader
        // remains. An exited leader with no other members needs only reaping.
        if completed.is_err() || !only_leader_remains(group) {
            let stopped = signal_group(group, SIGSTOP);
            let killed = signal_group(group, SIGKILL);
            if killed.is_err() {
                let _ = child.kill();
            }
            if let Err(error) = stopped.and(killed)
                && !only_leader_remains(group)
            {
                let _ = child.wait();
                return Err(format!("cannot stop isolated process group: {error}"));
            }
        }
        let status = child.wait();
        completed?;
        status.map_err(|error| format!("cannot reap isolation leader: {error}"))
    }

    pub(super) fn run(
        approval: &Approval,
        executable: &Path,
        cwd: &Path,
        timeout: Duration,
    ) -> Result<Output, String> {
        let cwd = private_working_directory(cwd)?;
        let profile = sandbox_profile(approval, &cwd)?;
        let started = Instant::now();
        let mut child = Command::new(SANDBOX)
            .arg("-p")
            .arg(profile)
            .arg(executable)
            .args(&approval.args)
            .current_dir(&cwd)
            .process_group(0)
            .env_clear()
            .envs(&approval.env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("cannot establish isolation: {error}"))?;
        let stdout = child.stdout.take().expect("stdout was piped");
        let stderr = child.stderr.take().expect("stderr was piped");
        let stdout = thread::spawn(move || capture(stdout));
        let stderr = thread::spawn(move || capture(stderr));
        let status = wait_for_group(&mut child, started, timeout)?;
        let stdout = stdout.join().map_err(|_| "stdout reader panicked")?;
        let stderr = stderr.join().map_err(|_| "stderr reader panicked")?;
        let output = Output {
            status,
            stdout: stdout.map_err(|error| error.to_string())?,
            stderr: stderr.map_err(|error| error.to_string())?,
        };
        if !output.status.success() && output.stderr.starts_with(b"sandbox-exec:") {
            return Err(format!(
                "cannot establish isolation: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(output)
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;

    pub(super) fn run(
        _approval: &Approval,
        _executable: &Path,
        _cwd: &Path,
        _timeout: Duration,
    ) -> Result<Output, String> {
        Err("no mandatory isolation backend for this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_adr0358_i5_i6_a5_checks_preparation_before_starting() {
        let executable = Path::new("/not/launched");
        let approval = Approval {
            executable: Some(executable.into()),
            args: vec!["fixed".into()],
            ..Approval::default()
        };
        assert!(validate(&approval, executable, &["fixed".into()], &[], &[]).is_ok());
        assert!(validate(&approval, executable, &["different".into()], &[], &[]).is_err());
        assert!(validate(&approval, Path::new("/not/approved"), &[], &[], &[]).is_err());
        assert!(
            validate(
                &approval,
                executable,
                &["fixed".into()],
                &[],
                &[(OsString::from("PATH"), OsString::from("/not/approved"))],
            )
            .is_err()
        );
    }

    #[test]
    fn root_adr0370_i4_rejects_legacy_and_unbound_child_modes() {
        let mut approval = Approval::default();
        approval.children.insert(PathBuf::from("/legacy"));
        assert!(
            validate_root(&approval)
                .unwrap_err()
                .contains("does not enforce argv")
        );
        approval.children.clear();
        approval.parent = Some("ancestor".into());
        assert!(
            validate_root(&approval)
                .unwrap_err()
                .contains("authorized parent")
        );
    }

    #[test]
    fn root_adr0358_i3_a5_rejects_bad_approval_digest() {
        assert!(
            file(Path::new("/usr/bin/true"), &"0".repeat(64))
                .unwrap_err()
                .contains("SHA-256 mismatch")
        );
        assert!(canonical_absolute(Path::new("relative/runtime")).is_err());
    }
}

#[cfg(all(test, target_os = "macos"))]
mod child_process_tests {
    use super::*;
    use crate::graph::sha256;
    use std::os::unix::fs::DirBuilderExt;
    use std::process::Command;
    use std::time::Instant;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    #[ignore = "requires a macOS host with Seatbelt and a C compiler"]
    fn root_adr0358_i5_i6_a6_confines_approved_children_and_stops_the_group() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("mimoid-child-isolation-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let scratch = Scratch(root);
        let root = &scratch.0;
        let source = root.join("fixture.c");
        let executable = root.join("parent");
        let child = root.join("child");
        let grandchild = root.join("grandchild");
        fs::write(&source, include_str!("fixtures/child-isolation.c")).unwrap();
        assert!(
            Command::new("cc")
                .arg(&source)
                .arg("-o")
                .arg(&executable)
                .status()
                .unwrap()
                .success()
        );
        fs::copy(&executable, &child).unwrap();
        fs::copy(&executable, &grandchild).unwrap();
        let digest = sha256(&executable).unwrap();
        let invoke =
            |case: &str, approved_grandchild: bool, extra: Option<&str>, limit: Duration| {
                let work = root.join(case);
                fs::DirBuilder::new().mode(0o700).create(&work).unwrap();
                let approval = root.join(format!("{case}.approval"));
                let mut lock = format!(
                    "version\t1\nexec\t{}\t{digest}\nchild\t{}\t{digest}\n",
                    executable.display(),
                    child.display()
                );
                if approved_grandchild {
                    lock.push_str(&format!("child\t{}\t{digest}\n", grandchild.display()));
                }
                lock.push_str(&format!(
                    "arg\thelper\narg\t{}\narg\thelper\narg\t{}\narg\tleaf\n",
                    child.display(),
                    grandchild.display()
                ));
                if let Some(extra) = extra {
                    lock.push_str(&format!("arg\t{extra}\n"));
                }
                fs::write(&approval, lock).unwrap();
                (
                    platform::run(&load(&approval).unwrap(), &executable, &work, limit),
                    work,
                )
            };

        let (denied, _) = invoke("denied", false, None, Duration::from_secs(2));
        assert_eq!(denied.unwrap().status.code(), Some(20));
        let (approved, _) = invoke("approved", true, None, Duration::from_secs(2));
        let approved = approved.unwrap();
        assert!(approved.status.success(), "{approved:?}");
        assert_eq!(approved.stdout, b"approved grandchild\n");

        let started = Instant::now();
        let (timeout, work) = invoke("timeout", true, Some("wait"), Duration::from_millis(500));
        assert!(timeout.unwrap_err().contains("timed out"));
        assert!(
            work.join("ready").is_file(),
            "grandchild reached its blocking state"
        );
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "group output pipes closed"
        );

        let (abandon, work) = invoke("abandon", true, Some("abandon"), Duration::from_secs(3));
        assert!(abandon.unwrap().status.success());
        assert!(work.join("ready").is_file());
    }
    #[test]
    #[ignore = "requires a macOS host with Seatbelt and a C compiler"]
    fn root_adr0370_i1_a1_checks_descendant_arguments() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("mimoid-0370-child-argv-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let scratch = Scratch(root);
        let root = &scratch.0;
        let source = root.join("fixture.c");
        let executable = root.join("program");
        let child_work = root.join("child-work");
        let grandchild_work = root.join("grandchild-work");
        for work in [&child_work, &grandchild_work] {
            fs::DirBuilder::new().mode(0o700).create(work).unwrap();
        }
        fs::write(&source, include_str!("fixtures/child-isolation.c")).unwrap();
        assert!(
            Command::new("cc")
                .arg(&source)
                .arg("-o")
                .arg(&executable)
                .status()
                .unwrap()
                .success()
        );
        let digest = sha256(&executable).unwrap();
        let base = format!("version\t1\nexec\t{}\t{digest}\n", executable.display());
        let definition = |id: &str, parent: &str, mode: &str, cwd: &Path| {
            format!(
                "{base}id\t{id}\nparent\t{parent}\ncwd\t{}\nargv0\t{}\nlaunch\t{mode}\narg\tapproved-argv\narg\t\narg\tselected\nenv\tMIMOID_FIXTURE\tapproved\n",
                cwd.display(),
                executable.display()
            )
        };
        let grandchild = root.join("grandchild.approval");
        fs::write(
            &grandchild,
            definition("grandchild", "child", "broker-exec", &grandchild_work),
        )
        .unwrap();
        let child = root.join("child.approval");
        fs::write(
            &child,
            definition("child", "parent", "broker-exec", &child_work)
                + &format!(
                    "allow-invocation\tgrandchild\t{}\n",
                    sha256(&grandchild).unwrap()
                ),
        )
        .unwrap();
        let spawn = root.join("spawn.approval");
        fs::write(
            &spawn,
            definition("spawn", "parent", "posix-spawn", &child_work),
        )
        .unwrap();
        let parent = root.join("parent.approval");
        fs::write(
            &parent,
            format!(
                "{base}id\tparent\nallow-invocation\tchild\t{}\nallow-invocation\tspawn\t{}\n",
                sha256(&child).unwrap(),
                sha256(&spawn).unwrap(),
            ),
        )
        .unwrap();

        let request = |id: &str, cwd: &Path| ChildInvocation {
            id: id.into(),
            executable: executable.clone(),
            argv0: executable.clone().into_os_string(),
            args: ["approved-argv", "", "selected"]
                .map(OsString::from)
                .to_vec(),
            cwd: cwd.into(),
            env: vec![("MIMOID_FIXTURE".into(), "approved".into())],
            launch: Launch::BrokerExec,
        };
        let timeout = Duration::from_secs(2);
        let run = |parent: &Path, approval: &Path, work: &Path, requested: &ChildInvocation| {
            run_child_approved(parent, approval, work, &[], timeout, requested)
        };

        let mut denied = request("child", &child_work);
        denied.args.remove(1);
        assert!(
            run(&parent, &child, &child_work, &denied)
                .unwrap_err()
                .contains("argument list")
        );
        denied.args = ["approved-argv", "selected", ""]
            .map(OsString::from)
            .to_vec();
        assert!(
            run(&parent, &child, &child_work, &denied)
                .unwrap_err()
                .contains("argument list")
        );
        denied = request("child", &child_work);
        denied.argv0 = "alias".into();
        assert!(
            run(&parent, &child, &child_work, &denied)
                .unwrap_err()
                .contains("argv[0]")
        );
        denied = request("child", &child_work);
        denied.env[0].1 = "different".into();
        assert!(
            run(&parent, &child, &child_work, &denied)
                .unwrap_err()
                .contains("environment")
        );
        denied = request("child", &grandchild_work);
        assert!(
            run(&parent, &child, &child_work, &denied)
                .unwrap_err()
                .contains("working directory")
        );
        denied = request("grandchild", &grandchild_work);
        assert!(
            run(&parent, &grandchild, &grandchild_work, &denied)
                .unwrap_err()
                .contains("not authorized by parent")
        );
        denied = request("spawn", &child_work);
        denied.launch = Launch::PosixSpawn;
        assert!(
            run(&parent, &spawn, &child_work, &denied)
                .unwrap_err()
                .contains("posix_spawn is unavailable")
        );
        assert!(!child_work.join("entry.started").exists());
        assert!(!grandchild_work.join("entry.started").exists());

        let legacy = root.join("legacy.approval");
        fs::write(
            &legacy,
            definition("legacy", "parent", "broker-exec", &child_work)
                + &format!("child\t{}\t{digest}\n", executable.display()),
        )
        .unwrap();
        assert!(
            run_approved(&legacy, &child_work, &[], timeout)
                .unwrap_err()
                .contains("does not enforce argv")
        );
        assert!(
            run_approved(&child, &child_work, &[], timeout)
                .unwrap_err()
                .contains("authorized parent")
        );

        for (parent, approval, id, work) in [
            (&parent, &child, "child", &child_work),
            (&child, &grandchild, "grandchild", &grandchild_work),
        ] {
            let output = run(parent, approval, work, &request(id, work)).unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"exact child argv\n");
            assert!(work.join("entry.started").is_file());
        }
    }
}
