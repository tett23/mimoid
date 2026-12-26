//! Fail-closed launcher for an approved upstream operation.
//!
//! Approvals are a separate, operator-supplied TSV. They are not resolved from
//! the upstream project. Version 1 supports exactly one invocation:
//! `version 1`, one `exec ABSOLUTE_PATH SHA256` for the main tool, optional
//! `child`, `runtime` (a loadable library), or `read` (data only) records
//! with an absolute path and SHA256, then ordered
//! `arg VALUE` entries and `env NAME VALUE` entries. Fields are tab-separated.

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
    children: BTreeSet<PathBuf>,
    inputs: BTreeSet<PathBuf>,
    runtime: BTreeSet<PathBuf>,
    args: Vec<OsString>,
    env: BTreeMap<OsString, OsString>,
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

/// Execute only a pinned, separately approved invocation. The macOS backend
/// currently admits one process, with known successors through exec. Work must
/// be a private directory created for this invocation. Unsupported platforms
/// and unavailable isolation are errors and never fall back to a direct launch.
pub(crate) fn run(
    executable: &Path,
    args: &[OsString],
    cwd: &Path,
    readable: &[PathBuf],
    env: &[(OsString, OsString)],
    timeout: Duration,
    approval: &Path,
) -> Result<Output, String> {
    let approval = load(approval)?;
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
    let approval = load(approval)?;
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
    platform::run(&approval, executable, work, timeout)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::io::{self, Read};
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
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
            "(version 1)\n(deny default)\n(deny network*)\n(deny process-fork)\n\
             (allow file-read-data (literal \"/\"))\n\
             (allow sysctl-read (sysctl-name \"hw.pagesize_compat\"))\n\
             (allow file-read* file-write* (subpath {work}))\n"
        );
        for path in approval
            .executable
            .iter()
            .chain(&approval.children)
            .chain(&approval.runtime)
            .chain(&approval.inputs)
        {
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
            .chain(&approval.children)
            .chain(&approval.runtime)
        {
            profile.push_str(&format!(
                "(allow file-map-executable (literal {}))\n",
                quoted(path)?
            ));
        }
        for path in approval.executable.iter().chain(&approval.children) {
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

    pub(super) fn run(
        approval: &Approval,
        executable: &Path,
        cwd: &Path,
        timeout: Duration,
    ) -> Result<Output, String> {
        let cwd = private_working_directory(cwd)?;
        let profile = sandbox_profile(approval, &cwd)?;
        let mut child = Command::new(SANDBOX)
            .arg("-p")
            .arg(profile)
            .arg(executable)
            .args(&approval.args)
            .current_dir(&cwd)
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
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if started.elapsed() < timeout => {
                    thread::sleep(
                        Duration::from_millis(10).min(timeout - started.elapsed().min(timeout)),
                    );
                }
                result => {
                    // Fork is denied by the sandbox, so the one child is the full job.
                    let _ = child.kill();
                    let _ = child.wait();
                    break match result {
                        Ok(None) => Err(format!("isolated execution timed out after {timeout:?}")),
                        Err(error) => Err(format!("isolated execution: {error}")),
                        Ok(Some(_)) => unreachable!(),
                    };
                }
            }
        };
        let output = Output {
            status: status?,
            stdout: stdout
                .join()
                .map_err(|_| "stdout reader panicked")?
                .map_err(|error| error.to_string())?,
            stderr: stderr
                .join()
                .map_err(|_| "stderr reader panicked")?
                .map_err(|error| error.to_string())?,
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
    fn root_adr0358_i3_a5_rejects_bad_approval_digest() {
        assert!(
            file(Path::new("/usr/bin/true"), &"0".repeat(64))
                .unwrap_err()
                .contains("SHA-256 mismatch")
        );
        assert!(canonical_absolute(Path::new("relative/runtime")).is_err());
    }
}
