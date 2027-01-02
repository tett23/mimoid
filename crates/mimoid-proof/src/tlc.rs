//! TLC 2.19, the model checker of TLA+.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::{env, fs};

/// What the right version calls itself. It is in every output of TLC.
pub(crate) const VERSION: &str = "TLC2 Version 2.19 of 08 August 2024 (rev: 5a47802)";
/// The Java archive with TLC.
const JAR_ENV: &str = "TLA2TOOLS_JAR";

// The numbers of the messages that this module reads.
const BANNER: u32 = 2262;
const SUCCESS: u32 = 2193;
const COUNTS: u32 = 2199;
const DEPTH: u32 = 2194;
const PARSER: u32 = 3002;

pub(crate) struct Tlc {
    program: PathBuf,
    args: Vec<OsString>,
}

impl Tlc {
    /// The archive that `TLA2TOOLS_JAR` names, or else the `tlc` in `PATH`.
    pub(crate) fn find() -> Result<Self, String> {
        let missing = |why: &str| {
            format!(
                "TLC 2.19 is not installed: {why} (set {JAR_ENV} to tla2tools.jar of TLA+ v1.7.4, \
                 or put its tlc in PATH)"
            )
        };
        let Some(jar) = env::var_os(JAR_ENV) else {
            let program = in_path("tlc").ok_or_else(|| missing("there is no tlc in PATH"))?;
            return Ok(Self {
                program,
                args: Vec::new(),
            });
        };
        let path = (fs::canonicalize(&jar).ok())
            .filter(|j| j.is_file())
            .ok_or_else(|| missing(&format!("{} is not a file", Path::new(&jar).display())))?;
        let program = in_path("java").ok_or_else(|| missing("there is no java in PATH"))?;
        let args = ["-cp".into(), path.into(), "tlc2.TLC".into()].into();
        Ok(Self { program, args })
    }

    /// Visits all states of `module`, whose files are in `dir`, and gives their depth: how many
    /// states the shortest way to the farthest state has. Anything but a whole search without an
    /// error is an error.
    pub(crate) fn run(&self, dir: &Path, module: &str) -> Result<usize, String> {
        // TLC unpacks its own modules there. Two that run at once must not share the directory.
        let temp = dir.join("tmp");
        fs::create_dir(&temp).map_err(|e| format!("cannot make {}: {e}", temp.display()))?;
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args)
            .args(["-tool", "-workers", "1", "-metadir", "states"])
            .args(["-config", &format!("{module}.cfg")])
            .arg(format!("{module}.tla"))
            .current_dir(dir)
            .env(
                "JAVA_TOOL_OPTIONS",
                format!("\"-Djava.io.tmpdir={}\"", temp.display()),
            );
        // Java reads these as well, and they can name other places for the modules.
        for name in ["CLASSPATH", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS"] {
            cmd.env_remove(name);
        }
        let program = self.program.display();
        let out = (cmd.output()).map_err(|e| format!("cannot run {program}: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        depth(out.status, &text).map_err(|e| {
            e.unwrap_or_else(|| {
                let errors = String::from_utf8_lossy(&out.stderr);
                let lines: Vec<&str> = text.lines().chain(errors.lines()).collect();
                let version = lines.iter().find(|l| l.starts_with("TLC2 Version "));
                let what = match version {
                    Some(version) => (*version).to_owned(),
                    None => lines[lines.len().saturating_sub(5)..].join("\n"),
                };
                format!("{program} is not TLC 2.19 ({}): {what}", out.status)
            })
        })
    }
}

/// The file of `program` in one of the directories of `PATH`.
fn in_path(program: &str) -> Option<PathBuf> {
    let file = format!("{program}{}", env::consts::EXE_SUFFIX);
    env::split_paths(&env::var_os("PATH")?)
        .map(|d| d.join(&file))
        .find(|f| f.is_file())
}

/// What TLC writes between two marks with the option `-tool`.
struct Message {
    code: u32,
    /// 1 and 2 are errors, and 4 is a state.
    class: u32,
    text: String,
}

/// The messages of `output`, and the lines outside of them. What a specification prints is in
/// quotes and in one line, so it cannot look like a mark.
fn messages(output: &str) -> (Vec<Message>, Vec<&str>) {
    let (mut messages, mut others) = (Vec::<Message>::new(), Vec::new());
    let mut open = false;
    for line in output.lines() {
        let mark = (line.strip_prefix("@!@!@STARTMSG ")).and_then(|l| {
            let (code, class) = l.strip_suffix(" @!@!@")?.split_once(':')?;
            Some((code.parse().ok()?, class.parse().ok()?))
        });
        if let Some((code, class)) = mark {
            open = true;
            let text = String::new();
            messages.push(Message { code, class, text });
        } else if line.starts_with("@!@!@ENDMSG ") {
            open = false;
        } else if let (true, Some(m)) = (open, messages.last_mut()) {
            m.text.push_str(line);
            m.text.push('\n');
        } else {
            others.push(line);
        }
    }
    (messages, others)
}

/// The depth in an output of TLC. The error is `None` when the right version did not write it.
///
/// "No error has been found" is not enough: TLC also says so, with the exit code 0, when there
/// was no state at all and when the specification told it to stop early.
fn depth(status: ExitStatus, output: &str) -> Result<usize, Option<String>> {
    let (messages, others) = messages(output);
    let only = |code: u32| {
        let mut found = messages.iter().filter(|m| m.code == code);
        found.next().filter(|_| found.next().is_none())
    };
    if only(BANNER).map(|m| m.text.trim()) != Some(VERSION) {
        return Err(None);
    }
    let is_error = |m: &Message| matches!(m.class, 1 | 2);
    if !status.success() || messages.iter().any(is_error) {
        return Err(Some(reason(status, &messages, &others)));
    }
    let depth = only(DEPTH).and_then(|m| {
        let text = m.text.trim().strip_suffix('.')?;
        number(text.strip_prefix("The depth of the complete state graph search is ")?)
    });
    let counts = only(COUNTS).and_then(|m| counts(&m.text));
    let why = match (only(SUCCESS), counts, depth) {
        (Some(_), Some((1.., 0)), Some(depth @ 1..)) => return Ok(depth),
        (Some(_), Some((0, 0)), _) => "the specification has no initial state",
        (Some(_), Some((_, 1..)), _) => "TLC stopped before it had looked at all states",
        _ => "TLC did not finish",
    };
    Err(Some(why.to_owned()))
}

/// How many different states TLC found, and how many of those it did not look at.
fn counts(text: &str) -> Option<(usize, usize)> {
    let mut parts = text.trim().split(" states generated, ");
    parts.next()?;
    let (found, left) = parts.next()?.split_once(" distinct states found, ")?;
    Some((
        number(found)?,
        number(left.strip_suffix(" states left on queue.")?)?,
    ))
}

fn number(text: &str) -> Option<usize> {
    text.replace(',', "").parse().ok()
}

/// Why TLC failed: its errors with the states that lead there, or else what its parser wrote.
fn reason(status: ExitStatus, messages: &[Message], others: &[&str]) -> String {
    // The message about an error of the parser does not have the error.
    let texts = (messages.iter()).filter(|m| matches!(m.class, 1 | 2 | 4) && m.code != PARSER);
    let mut lines: Vec<&str> = (texts.flat_map(|m| m.text.lines()))
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        let noise = ["Parsing file ", "Semantic processing "];
        let others = others.iter().map(|l| l.trim_end());
        lines = others
            .filter(|l| !l.is_empty() && !noise.iter().any(|n| l.starts_with(n)))
            .collect();
    }
    match lines.len() {
        0 => format!("TLC did not finish ({status})"),
        n if n > 100 => format!("{}\n({} more lines)", lines[..100].join("\n"), n - 100),
        _ => lines.join("\n"),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn message(code: u32, class: u32, text: &str) -> String {
        format!("@!@!@STARTMSG {code}:{class} @!@!@\n{text}\n@!@!@ENDMSG {code} @!@!@\n")
    }

    fn good() -> [String; 4] {
        [
            (BANNER, VERSION),
            (
                SUCCESS,
                "Model checking completed. No error has been found.",
            ),
            (
                COUNTS,
                "1,700 states generated, 1,500 distinct states found, 0 states left on queue.",
            ),
            (
                DEPTH,
                "The depth of the complete state graph search is 1,016.",
            ),
        ]
        .map(|(code, text)| message(code, 0, text))
    }

    /// The result for what `wait` returns as `status`.
    fn read(status: i32, output: &str) -> Result<usize, String> {
        depth(ExitStatus::from_raw(status), output)
            .map_err(|e| e.unwrap_or_else(|| "another version".to_owned()))
    }

    #[test]
    fn adr0471_i9_only_a_whole_search_is_a_result() {
        assert_eq!(read(0, &good().concat()), Ok(1016));
        for (status, what) in [(1 << 8, "an exit code"), (9, "a signal")] {
            assert!(read(status, &good().concat()).is_err(), "{what}");
        }
        for i in 0..4 {
            let mut some = good();
            some[i].clear();
            assert!(read(0, &some.concat()).is_err(), "without {i}");
            let mut twice = good();
            twice[i] = twice[i].repeat(2);
            assert!(read(0, &twice.concat()).is_err(), "{i} twice");
            assert!(read(0, &good()[..i].concat()).is_err(), "cut at {i}");
        }
        for (at, from, to, want) in [
            (0, "2.19", "2.20", "another version"),
            (0, "5a47802", "0000000", "another version"),
            (2, " 0 states left", " 1 states left", "TLC stopped before"),
            (2, "1,500", "0", "no initial state"),
            (2, "1,500", "many", "did not finish"),
            (3, "1,016", "", "did not finish"),
        ] {
            let mut other = good();
            other[at] = other[at].replace(from, to);
            let e = read(0, &other.concat()).unwrap_err();
            assert!(e.contains(want), "{to}: {e}");
        }
    }

    #[test]
    fn adr0471_i9_errors_of_tlc_are_shown() {
        let text = good().concat();
        let error = message(2110, 1, "Invariant Mutex is violated.");
        let state = message(2217, 4, "1: <Initial predicate>\nx = 0\n");
        // Even when the exit code is 0.
        for status in [0, 12 << 8] {
            let e = read(status, &format!("{text}{error}{state}")).unwrap_err();
            assert_eq!(
                e,
                "Invariant Mutex is violated.\n1: <Initial predicate>\nx = 0"
            );
        }
        let parser = "Parsing file a\n\nUnknown operator: `Log_A'.\n";
        let empty = message(PARSER, 1, "Parsing or semantic analysis failed.");
        let e = read(150 << 8, &format!("{text}{parser}{empty}")).unwrap_err();
        assert_eq!(e, "Unknown operator: `Log_A'.");
        let e = read(9, &good()[0]).unwrap_err();
        assert!(e.contains("did not finish (signal: 9"), "{e}");
    }
}
