//! Root ADR 0475: the model of the threads against `threads.c` and `Conc.hs`, in both directions.
//! `scripts/ci/check-threads-model.sh` runs these tests with TLC 2.19, and says how many threads the
//! replay has. With three, all errors of `mutants.rs` are tried, and not only some.
#![cfg(unix)]

#[allow(dead_code)]
#[path = "../adr0475/mod.rs"]
mod model;

use model::harness::{Parts, Run, compiler_with_conc, log, replay};
use model::log::{Events, Sizes};
use model::mutants::{CONC_HS, FoundBy, MUTANTS, Mutant, THREADS_C, WITHOUT_HOLD, mutant};
use model::paths::{Counts, Graph};
use model::tlc::{MODEL, Size, Tlc};
use model::{Dir, map, root, text};
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Instant;

const COMPILER: &str = env!("CARGO_BIN_EXE_mimoid-hs");
/// How many lines of a log TLC reads.
const LINES: usize = 3000;

static TLC: LazyLock<Tlc> = LazyLock::new(|| Tlc::find().unwrap());
static DRIVE: LazyLock<Parts> = LazyLock::new(|| drive(Path::new(COMPILER)));
static HARNESS: LazyLock<PathBuf> = LazyLock::new(|| DRIVE.link(&DRIVE.shim, "drive").unwrap());
static TWO: LazyLock<Paths> = LazyLock::new(|| Paths::new(&text(MODEL), size(FoundBy::Two)));
static THREE: LazyLock<Paths> = LazyLock::new(|| Paths::new(&text(MODEL), size(FoundBy::Three)));
static THREE_TWICE: LazyLock<Paths> =
    LazyLock::new(|| Paths::new(&text(MODEL), size(FoundBy::ThreeTwice)));

/// The model in which the replay finds an error. Each is small, and together they have two threads
/// that wait for a third, and all operations.
fn size(found_by: FoundBy) -> Size {
    let (threads, others): (_, &[_]) = match found_by {
        FoundBy::Two | FoundBy::Log => (2, &[]),
        FoundBy::Three => (3, &[("MaxOps", "1")]),
        FoundBy::ThreeTwice => (3, &[("Thunks", "{}"), ("MaxSwitches", "0")]),
    };
    Size { threads, others }
}

fn threads() -> usize {
    let n = std::env::var("MIMOID_THREADS_MODEL").expect("run scripts/ci/check-threads-model.sh");
    n.parse().unwrap()
}

fn drive(compiler: &Path) -> Parts {
    Parts::compile(
        compiler,
        &root().join("languages/haskell/tests/adr0475/Drive.hs"),
    )
    .unwrap()
}

/// The paths through a graph of TLC.
struct Paths {
    dir: Dir,
    counts: Counts,
}

impl Paths {
    fn new(model: &str, size: Size) -> Self {
        Self::of(model, size, false)
    }

    fn of(model: &str, size: Size, checks: bool) -> Self {
        let dir = Dir::new();
        let start = Instant::now();
        let dot = TLC
            .graph(&dir, model, size, checks)
            .unwrap_or_else(|e| panic!("{e}"));
        let dumped = start.elapsed();
        let graph = Graph::read(BufReader::new(File::open(&dot).unwrap())).unwrap();
        fs::remove_file(&dot).unwrap();
        let mut paths = String::new();
        let counts = graph.write(&graph.plan().unwrap(), &mut paths).unwrap();
        dir.write("paths", &paths);
        println!(
            "{size:?}: {counts:?}; graph {dumped:.0?}, paths {:.0?}",
            start.elapsed() - dumped
        );
        Self { dir, counts }
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("paths")
    }

    fn replay_all(&self, harness: &Path) {
        let start = Instant::now();
        let done = replay(harness, &self.file(), false, 10).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(done, (self.counts.paths, self.counts.steps));
        println!(
            "replayed {} paths with {} steps in {:.0?}",
            done.0,
            done.1,
            start.elapsed()
        );
    }
}

#[test]
fn adr0475_a1_every_transition_replays() {
    // TLC checks the properties of the model on the way.
    let size = Size {
        threads: threads(),
        others: &[],
    };
    Paths::of(&text(MODEL), size, true).replay_all(&HARNESS);
    THREE.replay_all(&HARNESS);
    THREE_TWICE.replay_all(&HARNESS);
    if size.threads > 2 {
        TWO.replay_all(&HARNESS);
    }
}

fn events(log: &str, sizes: Option<Sizes>) -> Events {
    let map = map::read(&text("formal/HaskellThreads.map.tsv")).unwrap();
    Events::read(log, &map, sizes, LINES).unwrap_or_else(|e| panic!("{e}"))
}

fn follows(log: &str, sizes: Option<Sizes>) -> Result<(), String> {
    TLC.follows(&text(MODEL), &events(log, sizes), log)
}

#[test]
fn adr0475_i4_random_runs_follow_the_model() {
    let small = Sizes {
        threads: 3,
        mvars: 2,
        thunks: 2,
        ops: 6,
    };
    let large = Sizes {
        threads: 6,
        mvars: 2,
        thunks: 3,
        ops: 12,
    };
    let mut gave = 0;
    for seed in 1..=12 {
        let sizes = if seed % 2 == 0 { large } else { small };
        // Half of them often give the turn at a safepoint.
        let every = if seed % 4 > 1 { 7 } else { 0 };
        let (text, code) = log(
            &HARNESS,
            Some(sizes),
            Run {
                seed,
                every,
                ..Run::default()
            },
        );
        assert!(
            matches!(code, Some(0 | 70)),
            "seed {seed}: {code:?}\n{text}"
        );
        follows(&text, Some(sizes)).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        gave += text.matches("W rt_safepoint").count();
    }
    assert!(gave > 0, "no run gave the turn at a safepoint");
}

/// The log of a program of ADR 0216.
fn program_log(parts: &Parts, shim: &str) -> String {
    let run = Run {
        input: true,
        ..Run::default()
    };
    let (text, _) = log(&parts.link(shim, "with-log").unwrap(), None, run);
    text
}

fn program(name: &str) -> Parts {
    Parts::compile(
        Path::new(COMPILER),
        &root().join("languages/haskell/tests/adr0216").join(name),
    )
    .unwrap()
}

#[test]
fn adr0475_i4_programs_of_adr_0216_follow_the_model() {
    for name in ["thunks.hs", "order.hs"] {
        let parts = program(name);
        let text = program_log(&parts, &parts.shim);
        follows(&text, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(events(&text, None).stopped.is_none(), "{name}");
    }
}

#[test]
fn adr0475_i4_log_ends_where_the_model_has_no_handle() {
    let parts = program("close.hs");
    let text = program_log(&parts, &parts.shim);
    let (line, function) = events(&text, None).stopped.expect("a wait for a handle");
    println!("close.hs: the model ends at line {line}, {function}");
    assert_eq!(function, "t_wait_for_handle");
    follows(&text, None).unwrap();
}

#[test]
fn adr0475_i4_return_between_two_unparks_follows() {
    // Thread 2 reads, 3 takes, 4 sleeps and 1 puts. The sleep ends after the first unpark.
    let sizes = Sizes {
        threads: 4,
        mvars: 1,
        thunks: 1,
        ops: 4,
    };
    let run = Run {
        script: Some("14,5,3,2"),
        gap: true,
        ..Run::default()
    };
    let (text, code) = log(&HARNESS, Some(sizes), run);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.lines()
            .any(|l| l.starts_with("U t_unpark 1 1 2,4,3, ")),
        "{text}"
    );
    follows(&text, Some(sizes)).unwrap();
}

#[test]
fn adr0475_i4_safepoint_follows() {
    // threads.c has this for tests: every safepoint gives the turn.
    let shim = format!("#define T_YIELD_ALWAYS\n{}", DRIVE.shim);
    let harness = DRIVE.link(&shim, "always").unwrap();
    let sizes = Sizes {
        threads: 2,
        mvars: 1,
        thunks: 1,
        ops: 4,
    };
    let run = Run {
        script: Some("3414,4343"),
        ..Run::default()
    };
    let (text, _) = log(&harness, Some(sizes), run);
    assert!(text.contains("W rt_safepoint"), "{text}");
    follows(&text, Some(sizes)).unwrap();
}

#[test]
fn adr0475_i4_log_of_one_line_and_changed_last_line() {
    let sizes = Sizes {
        threads: 2,
        mvars: 1,
        thunks: 1,
        ops: 2,
    };
    let (text, _) = log(
        &HARNESS,
        Some(sizes),
        Run {
            script: Some("41,31"),
            ..Run::default()
        },
    );
    let first = text.lines().find(|l| l.starts_with("U ")).expect("a state");
    follows(first, Some(sizes)).unwrap();

    let lines: Vec<&str> = text
        .lines()
        .take_while(|l| !l.starts_with("Q q 1 0"))
        .collect();
    let end = lines
        .iter()
        .rposition(|l| l.starts_with("U ") || l.starts_with("W "))
        .unwrap();
    follows(&lines[..=end].join("\n"), Some(sizes)).unwrap();
    // Another thread has the turn.
    let mut words: Vec<&str> = lines[end].split(' ').collect();
    words[3] = if words[3] == "1" { "2" } else { "1" };
    let wrong = words.join(" ");
    let e = follows(
        &[&lines[..end], &[wrong.as_str()]].concat().join("\n"),
        Some(sizes),
    )
    .unwrap_err();
    assert!(
        e.contains(&format!(
            "line {} of the log is not a step of the model: `{wrong}`",
            end + 1
        )),
        "{e}"
    );
}

/// Checks that the error is found as the table says, and gives what the check says.
fn find(m: &Mutant) -> String {
    let dir = Dir::new();
    let paths = match m.found_by {
        FoundBy::Three => &*THREE,
        FoundBy::ThreeTwice => &*THREE_TWICE,
        FoundBy::Two | FoundBy::Log => &*TWO,
    };
    let result = match m.path {
        THREADS_C if m.found_by == FoundBy::Log => {
            let parts = program("thunks.hs");
            follows(&program_log(&parts, &m.apply(&parts.shim)), None)
        }
        THREADS_C => {
            let harness = DRIVE.link(&m.apply(&DRIVE.shim), m.id).unwrap();
            replay(&harness, &paths.file(), true, 10).map(|_| ())
        }
        CONC_HS => {
            let compiler =
                compiler_with_conc(&dir, Path::new(COMPILER), &text(CONC_HS), &m.text()).unwrap();
            let parts = drive(&compiler);
            let harness = parts.link(&parts.shim, m.id).unwrap();
            replay(&harness, &paths.file(), true, 10).map(|_| ())
        }
        _ => replay(
            &HARNESS,
            &Paths::new(&m.text(), size(m.found_by)).file(),
            true,
            10,
        )
        .map(|_| ()),
    };
    let e = result.expect_err(m.id);
    // Not because the check itself did not work.
    let found = if m.found_by == FoundBy::Log {
        "is not a step of the model"
    } else {
        "path "
    };
    assert!(e.contains(found), "{}: {e}", m.id);
    println!("{}: {}", m.id, e.lines().next().unwrap_or_default());
    e
}

#[test]
fn adr0475_i2_lost_token_shows_the_step_and_both_states() {
    let e = find(mutant("C4"));
    assert!(
        e.contains("path ") && e.contains(": code now=") && e.contains("; model now="),
        "{e}"
    );
}

#[test]
fn adr0475_a2_errors_in_the_code_are_found() {
    for m in MUTANTS.iter().filter(|m| m.path != MODEL) {
        if threads() > 2 || ["C1", "C10", "H2", "H5"].contains(&m.id) {
            find(m);
        }
    }
}

#[test]
fn adr0475_a3_errors_in_the_model_are_found() {
    for id in ["M1", "M2", "M3"] {
        find(mutant(id));
    }
}

#[test]
fn adr0475_a5_model_finds_what_mvar_did_before_it_held_the_turn() {
    let model = WITHOUT_HOLD.iter().fold(text(MODEL), |text, (old, new)| {
        assert!(text.contains(old), "{old}");
        text.replace(old, new)
    });
    let e = TLC.check(&model, size(FoundBy::Two)).unwrap_err();
    assert!(
        e.contains("Invariant WaiterIsRegistered is violated"),
        "{e}"
    );
    // The same error in Conc.hs.
    find(mutant("H10"));
}
