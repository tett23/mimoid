//! Lean v4.36.0 and the programs that come with it.

use crate::json::Json;
use crate::sources::file_of;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};

pub(crate) const VERSION: &str = "4.36.0";
/// The commit of the version, which `leanexport` writes as well.
pub(crate) const COMMIT: &str = "611c117bfaf7b7ae1cfcf246ce6fba31e8f509e9";
/// The directory with the programs of Lean, when they are not where `elan` puts them.
const BIN_ENV: &str = "MIMOID_LEAN_BIN";

pub(crate) struct Lean {
    bin: PathBuf,
}

impl Lean {
    /// The Lean that `MIMOID_LEAN_BIN` names, or else the one that `elan` installed, or else the
    /// one in `PATH`.
    pub(crate) fn find() -> Result<Self, String> {
        let dirs: Vec<PathBuf> = match env::var_os(BIN_ENV) {
            Some(dir) => vec![PathBuf::from(dir)],
            None => {
                let elan = env::var_os("ELAN_HOME")
                    .map(PathBuf::from)
                    .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".elan")));
                let toolchain = format!("toolchains/leanprover--lean4---v{VERSION}/bin");
                (elan.map(|e| e.join(toolchain)).into_iter())
                    .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default()))
                    .collect()
            }
        };
        dirs.into_iter()
            .filter(|d| {
                let has = |tool: &str| {
                    d.join(format!("{tool}{}", env::consts::EXE_SUFFIX))
                        .is_file()
                };
                ["lean", "leanexport", "con-leche"].into_iter().all(has)
            })
            .map(|bin| Self { bin })
            .find(Self::is_right_version)
            .ok_or_else(|| {
                format!(
                    "Lean v{VERSION} is not installed (run `elan toolchain install \
                     leanprover/lean4:v{VERSION}`, or set {BIN_ENV} to its bin directory)"
                )
            })
    }

    fn is_right_version(&self) -> bool {
        self.command("lean", &[])
            .arg("--version")
            .output()
            .is_ok_and(|o| {
                let text = String::from_utf8_lossy(&o.stdout).into_owned();
                o.status.success()
                    && text.contains(&format!("version {VERSION},"))
                    && text.contains(COMMIT)
            })
    }

    /// `tool`, which looks for compiled modules below `roots`.
    fn command(&self, tool: &str, roots: &[&Path]) -> Command {
        let mut cmd = Command::new(self.bin.join(tool));
        let path = env::var_os("PATH").unwrap_or_default();
        let path = [self.bin.clone()]
            .into_iter()
            .chain(env::split_paths(&path));
        cmd.env(
            "PATH",
            env::join_paths(path).unwrap_or_else(|_| OsString::from(&self.bin)),
        )
        .env("LEAN_PATH", env::join_paths(roots).unwrap_or_default());
        for name in ["LEAN_SYSROOT", "LEAN_SRC_PATH", "LEAN_OPTS", "LEAN_CC"] {
            cmd.env_remove(name);
        }
        cmd
    }

    fn output(&self, tool: &str, cmd: &mut Command) -> Result<Output, String> {
        cmd.output().map_err(|e| format!("cannot run {tool}: {e}"))
    }

    /// Compiles the file of `module` below `root`. Each error has its line in the file, if Lean
    /// gives one.
    pub(crate) fn compile(
        &self,
        root: &Path,
        module: &str,
        roots: &[&Path],
    ) -> Result<(), Vec<(Option<i64>, String)>> {
        let file = root.join(file_of(module));
        let fail = |e| vec![(None, e)];
        let mut cmd = self.command("lean", roots);
        cmd.current_dir(root).arg("--json").arg("-R").arg(root);
        cmd.arg("-o").arg(file.with_extension("olean"));
        cmd.arg("-i").arg(file.with_extension("ilean")).arg(&file);
        let out = self.output("lean", &mut cmd).map_err(fail)?;
        let text = String::from_utf8_lossy(&out.stdout);
        let errors: Vec<_> = (text.lines().filter_map(Json::parse))
            .filter(|m| m.get("severity").and_then(Json::str) == Some("error"))
            .map(|m| {
                let line = m.get("pos").and_then(|p| p.get("line")).and_then(Json::num);
                let data = m.get("data").and_then(Json::str).unwrap_or_default();
                (line, data.trim().to_owned())
            })
            .collect();
        match errors.is_empty() {
            false => Err(errors),
            true if out.status.success() => Ok(()),
            true => Err(fail(format!("lean failed: {}", last_lines(&out)))),
        }
    }

    /// The declarations that `names` of `module` need, as `leanexport` writes them to `file`.
    pub(crate) fn export(
        &self,
        module: &str,
        names: &[String],
        roots: &[&Path],
        file: &Path,
    ) -> Result<String, String> {
        let mut cmd = self.command("leanexport", roots);
        let out = self.output("leanexport", cmd.arg(module).arg("--").args(names))?;
        if !out.status.success() {
            return Err(format!("leanexport failed: {}", last_lines(&out)));
        }
        fs::write(file, &out.stdout)
            .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
        String::from_utf8(out.stdout).map_err(|_| "leanexport wrote no UTF-8".to_owned())
    }

    /// Checks every declaration of `file` with the checker that is not a part of Lean itself.
    pub(crate) fn check(&self, file: &Path) -> Result<(), String> {
        let out = self.output("con-leche", self.command("con-leche", &[]).arg(file))?;
        let accepted = String::from_utf8_lossy(&out.stdout).contains("con-leche: accepted ");
        if out.status.success() && accepted {
            return Ok(());
        }
        let text = last_lines(&out);
        // A line about how the checker works is not a reason.
        let reasons = text.lines().filter(|l| !l.contains("modelled in-process"));
        let reasons = reasons.collect::<Vec<_>>().join("\n");
        Err(format!(
            "the checker does not accept the proofs ({}): {reasons}",
            out.status
        ))
    }
}

/// The last lines of what a program wrote.
fn last_lines(out: &Output) -> String {
    let text = [&out.stdout[..], &out.stderr[..]].concat();
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.trim().lines().collect();
    match lines.len() {
        0 => format!("no message, {}", out.status),
        n => lines[n.saturating_sub(3)..].join("\n"),
    }
}
