//! Programs with the harness: `after.c` around the `shim.c` of mimoid.

use super::log::Sizes;
use super::{Dir, root};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

/// What a log asks for, other than the sizes.
#[derive(Debug, Clone, Copy, Default)]
pub struct Run<'a> {
    pub seed: u32,
    /// The kinds of the operations of each thread. Without it they are random.
    pub script: Option<&'a str>,
    /// After how many uses of the lock a safepoint gives the turn. 0 leaves it to the clock.
    pub every: u32,
    /// Whether the input is open for a while, and then has a line.
    pub input: bool,
    /// Whether a delay ends just after the first `t_unpark`.
    pub gap: bool,
}

/// What mimoid gives to the C compiler for a program.
pub struct Parts {
    dir: Dir,
    args: Vec<String>,
    /// The C file with the whole of `threads.c`.
    pub shim: String,
}

impl Parts {
    /// Compiles a Haskell program with `compiler`, up to the C compiler.
    pub fn compile(compiler: &Path, program: &Path) -> Result<Self, String> {
        let dir = Dir::new();
        let cc = dir.write(
            "cc",
            "#!/bin/sh\nset -eu\nhere=$(dirname \"$0\")\nprintf '%s\\n' \"$@\" > \"$here/args\"\n\
             for a in \"$@\"; do case $a in */shim.c) cp -R \"$(dirname \"$a\")/.\" \"$here\";; esac; done\n",
        );
        executable(&cc);
        let out = (Command::new(compiler)
            .arg(program)
            .arg("-o")
            .arg(dir.path().join("program")))
        .env("CC", &cc)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", compiler.display()))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        let read = |name: &str| {
            fs::read_to_string(dir.path().join(name)).map_err(|e| format!("{name}: {e}"))
        };
        let (shim, args) = (read("shim.c")?, read("args")?);
        let temp = args
            .lines()
            .find_map(|a| a.strip_suffix("/shim.c"))
            .ok_or("no shim.c")?
            .to_owned();
        let here = dir.path().display().to_string();
        let args = args.lines().map(|a| a.replace(&temp, &here)).collect();
        Ok(Self { dir, args, shim })
    }

    /// Puts the harness around `shim` and makes the program `name`.
    pub fn link(&self, shim: &str, name: &str) -> Result<PathBuf, String> {
        let here = root().join("languages/haskell/tests/adr0475");
        let part =
            |name: &str| fs::read_to_string(here.join(name)).map_err(|e| format!("{name}: {e}"));
        let c = self.dir.write(
            &format!("{name}.c"),
            &(part("before.h")? + shim + &part("after.c")?),
        );
        let out = self.dir.path().join(name);
        let (old_c, old_out) = (
            self.dir.path().join("shim.c"),
            self.dir.path().join("program"),
        );
        let args = self.args.iter().map(Path::new).map(|a| match a {
            _ if a == old_c => c.as_path(),
            _ if a == old_out => out.as_path(),
            _ => a,
        });
        let result = (Command::new("cc").args(args).args(["-O1", "-w"]).output())
            .map_err(|e| format!("cannot run cc: {e}"))?;
        if result.status.success() {
            return Ok(out);
        }
        Err(String::from_utf8_lossy(&result.stderr).into_owned())
    }
}

/// Replays the paths, on all processors. The error shows the paths that differ.
/// `first` stops at the first of them.
pub fn replay(
    program: &Path,
    paths: &Path,
    first: bool,
    seconds: u32,
) -> Result<(usize, usize), String> {
    let jobs = thread::available_parallelism().map_or(2, std::num::NonZero::get);
    let run = |job: usize| {
        let mut cmd = Command::new(program);
        cmd.arg(paths)
            .args([job.to_string(), jobs.to_string()])
            .env("R_SECONDS", seconds.to_string());
        if first {
            cmd.env("R_FIRST", "1");
        }
        let out = cmd
            .output()
            .map_err(|e| format!("cannot run the harness: {e}"))?;
        Ok::<_, String>((
            String::from_utf8_lossy(&out.stdout).into_owned(),
            out.status,
        ))
    };
    let outputs: Vec<_> = thread::scope(|s| {
        let all: Vec<_> = (0..jobs).map(|job| s.spawn(move || run(job))).collect();
        all.into_iter()
            .map(|t| t.join().expect("a replay"))
            .collect::<Result<_, _>>()
    })?;
    let (mut done, mut steps, mut wrong) = (0, 0, String::new());
    for (text, status) in outputs {
        let last = text.lines().last().unwrap_or_default();
        let numbers: Vec<usize> = (last.split([' ', ',']).filter_map(|w| w.parse().ok())).collect();
        let [d, s, bad] = numbers[..] else {
            return Err(format!("the harness ended with {status}: {text}"));
        };
        done += d;
        steps += s;
        if bad > 0 {
            wrong += &text;
        }
    }
    if done == 0 {
        return Err("the replay has no path".to_owned());
    }
    if wrong.is_empty() {
        Ok((done, steps))
    } else {
        Err(wrong)
    }
}

/// Runs the program once and gives its log, and how it ended. `sizes` are those of Drive.hs.
pub fn log(program: &Path, sizes: Option<Sizes>, run: Run) -> (String, Option<i32>) {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = program.with_extension(format!("log{seq}"));
    let mut cmd = Command::new(program);
    cmd.env("R_LOG", &file).env("R_SEED", run.seed.to_string());
    if let Some(s) = sizes {
        for (name, n) in [
            ("R_THREADS", s.threads),
            ("R_MVARS", s.mvars),
            ("R_THUNKS", s.thunks),
            ("R_OPS", s.ops),
        ] {
            cmd.env(name, n.to_string());
        }
    }
    cmd.env("R_EVERY", run.every.to_string())
        .env("R_GAP", if run.gap { "1" } else { "0" });
    if let Some(script) = run.script {
        cmd.env("R_SCRIPT", script);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().expect("run the harness");
    let mut input = child.stdin.take().expect("the input");
    if run.input {
        thread::sleep(Duration::from_secs(1));
        let _ = input.write_all(b"line\n");
    }
    drop(input);
    let status = child.wait().expect("run the harness");
    let text = fs::read_to_string(&file).unwrap_or_default();
    let _ = fs::remove_file(&file);
    (text, status.code())
}

/// A copy of the compiler with another text of `Conc.hs`, which is in the program as it is.
pub fn compiler_with_conc(
    dir: &Dir,
    compiler: &Path,
    old: &str,
    new: &str,
) -> Result<PathBuf, String> {
    let mut bytes = fs::read(compiler).map_err(|e| format!("{}: {e}", compiler.display()))?;
    let places: Vec<usize> = (bytes.windows(old.len()).enumerate())
        .filter(|(_, w)| *w == old.as_bytes())
        .map(|(i, _)| i)
        .collect();
    if places.is_empty() {
        return Err("the compiler does not have Conc.hs".to_owned());
    }
    // The new text must fit. What it lacks is empty lines, and comments make room.
    let mut text = new.to_owned();
    while text.len() > old.len() {
        let start = text.find("\n-- ").ok_or("the new Conc.hs is too long")?;
        let end = text[start + 1..]
            .find('\n')
            .ok_or("the new Conc.hs is too long")?;
        text.replace_range(start..=start + end, "");
    }
    text += &"\n".repeat(old.len() - text.len());
    for at in places {
        bytes[at..at + text.len()].copy_from_slice(text.as_bytes());
    }
    let out = dir.path().join("compiler");
    fs::write(&out, bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    executable(&out);
    if cfg!(target_os = "macos") {
        // The system starts no program whose signature is of other bytes.
        let sign = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(&out)
            .output();
        let sign = sign.map_err(|e| format!("cannot run codesign: {e}"))?;
        if !sign.status.success() {
            return Err(String::from_utf8_lossy(&sign.stderr).into_owned());
        }
    }
    Ok(out)
}

fn executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("make a file executable");
}
