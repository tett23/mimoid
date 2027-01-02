//! TLC 2.19, for a graph of all states and for the log of a run.

use super::{Dir, text};
use std::env;
use std::ffi::OsString;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const MODEL: &str = "formal/HaskellThreads.tla";
pub const TRACE: &str = "formal/HaskellThreadsTrace.tla";
const VERSION: &str = "TLC2 Version 2.19 ";

/// How large the model is. The rest is as in `formal/HaskellThreads.cfg`.
#[derive(Debug, Clone, Copy)]
pub struct Size {
    pub threads: usize,
    /// Constants that are not as in the file.
    pub others: &'static [(&'static str, &'static str)],
}

pub struct Tlc {
    program: PathBuf,
    args: Vec<OsString>,
}

impl Tlc {
    /// The jar in `TLA2TOOLS_JAR`, or else the `tlc` in `PATH`.
    pub fn find() -> Result<Self, String> {
        Self::find_in(env::var_os("TLA2TOOLS_JAR"), env::var_os("PATH"))
    }

    pub fn find_in(jar: Option<OsString>, path: Option<OsString>) -> Result<Self, String> {
        let in_path = |name: &str| {
            (path.iter().flat_map(env::split_paths))
                .map(|d| d.join(name))
                .find(|p| p.is_file())
        };
        let missing = |why: &str| {
            format!("TLC 2.19 is not installed: {why} (set TLA2TOOLS_JAR, or put its tlc in PATH)")
        };
        let Some(jar) = jar else {
            let program = in_path("tlc").ok_or_else(|| missing("there is no tlc in PATH"))?;
            return Ok(Self {
                program,
                args: Vec::new(),
            });
        };
        if !Path::new(&jar).is_file() {
            return Err(missing(&format!(
                "{} is not a file",
                Path::new(&jar).display()
            )));
        }
        let program = in_path("java").ok_or_else(|| missing("there is no java in PATH"))?;
        let args = [
            "-XX:+UseParallelGC".into(),
            "-cp".into(),
            jar,
            "tlc2.TLC".into(),
        ];
        Ok(Self {
            program,
            args: args.into(),
        })
    }

    /// Runs TLC on `module` in `dir`, and gives what it writes.
    fn run(&self, dir: &Dir, module: &str, args: &[&str]) -> Result<String, String> {
        // TLC unpacks its own modules there. Two that run at once must not share the directory.
        let temp = dir.path().join("tmp");
        std::fs::create_dir_all(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
        let out = (Command::new(&self.program).args(&self.args))
            .args(["-metadir", "states", "-config", &format!("{module}.cfg")])
            .args(args)
            .arg(format!("{module}.tla"))
            .current_dir(dir.path())
            .env(
                "JAVA_TOOL_OPTIONS",
                format!("\"-Djava.io.tmpdir={}\"", temp.display()),
            )
            .output()
            .map_err(|e| format!("cannot run {}: {e}", self.program.display()))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if text.contains(VERSION) {
            return Ok(text);
        }
        Err(format!(
            "{} is not TLC 2.19: {text}",
            self.program.display()
        ))
    }

    /// Checks the properties of the model. An error is what TLC says.
    pub fn check(&self, model: &str, size: Size) -> Result<String, String> {
        let dir = Dir::new();
        dir.write("HaskellThreads.tla", model);
        dir.write("HaskellThreads.cfg", &config(size));
        let text = self.run(&dir, "HaskellThreads", &["-workers", "auto"])?;
        if text.contains("No error has been found") {
            Ok(text)
        } else {
            Err(text)
        }
    }

    /// Writes the graph of all states of the model to `dir/graph.dot`. An error of the model that
    /// `check` finds is one here too, if `checks`.
    pub fn graph(
        &self,
        dir: &Dir,
        model: &str,
        size: Size,
        checks: bool,
    ) -> Result<PathBuf, String> {
        dir.write("HaskellThreads.tla", model);
        let config = config(size);
        let lines = config.lines();
        let config: Vec<&str> = lines
            .filter(|l| checks || !l.starts_with("INVARIANT") && !l.starts_with("PROPERTY"))
            .collect();
        dir.write("HaskellThreads.cfg", &config.join("\n"));
        // TLC also writes how it checks the properties, which is large and not used.
        symlink("/dev/null", dir.path().join("graph_liveness.dot")).map_err(|e| e.to_string())?;
        let args = ["-workers", "auto", "-dump", "dot,actionlabels", "graph.dot"];
        let text = self.run(dir, "HaskellThreads", &args)?;
        if text.contains("No error has been found") {
            return Ok(dir.path().join("graph.dot"));
        }
        Err(text)
    }

    /// Whether the events are a behaviour of the model. The error has the line of the log that is
    /// not a step.
    pub fn follows(
        &self,
        model: &str,
        log: &super::log::Events,
        text_of_log: &str,
    ) -> Result<(), String> {
        let dir = Dir::new();
        dir.write("HaskellThreads.tla", model);
        dir.write("HaskellThreadsTrace.tla", &text(TRACE));
        dir.write("Log.tla", &log.module());
        dir.write("HaskellThreadsTrace.cfg", &log.config());
        let out = self.run(&dir, "HaskellThreadsTrace", &["-workers", "1"])?;
        if out.contains("Invariant NotEnd is violated") {
            return Ok(());
        }
        if !out.contains("No error has been found") {
            return Err(out);
        }
        let mut reached = out
            .lines()
            .filter_map(|l| l.strip_prefix("<<\"reached\", ")?.strip_suffix(">>"));
        let at = reached
            .next_back()
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(1)
            - 1;
        let line = log.lines[at];
        let words = text_of_log.lines().nth(line - 1).unwrap_or_default();
        Err(format!(
            "line {line} of the log is not a step of the model: `{words}` ({})",
            log.events[at]
        ))
    }
}

/// The settings of the model for this size.
fn config(size: Size) -> String {
    let all: Vec<String> = (1..=size.threads).map(|t| t.to_string()).collect();
    let mut config = text("formal/HaskellThreads.cfg");
    let mut set = |name: &str, value: &str| {
        let start = format!("    {name} = ");
        let old = config
            .lines()
            .find(|l| l.starts_with(&start))
            .unwrap_or_else(|| panic!("no {name}"));
        config = config.replace(old, &format!("{start}{value}"));
    };
    set("Threads", &format!("{{{}}}", all.join(", ")));
    for (name, value) in size.others {
        set(name, value);
    }
    config
}
