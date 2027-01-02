//! Root ADR 0475: the harness of the threads, without TLC. `lean/adr0475_tla.rs` has what needs TLC.
#![cfg(all(unix, feature = "peghs"))]

#[allow(dead_code)]
#[path = "adr0475/mod.rs"]
mod model;

use model::harness::{Parts, Run, log, replay};
use model::log::{Events, Sizes};
use model::mutants::THREADS_C;
use model::paths::Graph;
use model::tlc::{MODEL, Tlc};
use model::{Dir, map, root, text};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

const COMPILER: &str = env!("CARGO_BIN_EXE_mimoid-hs");

static DRIVE: LazyLock<Parts> = LazyLock::new(|| {
    Parts::compile(
        Path::new(COMPILER),
        &root().join("languages/haskell/tests/adr0475/Drive.hs"),
    )
    .unwrap()
});

/// A state of one thread as TLC writes it in a graph.
fn state(left: usize, place: &str, now: usize, ended: &str) -> String {
    let free = "[kind |-> \\\"none\\\", at |-> 0, op |-> <<0, 0>>, stage |-> \\\"none\\\"]";
    format!(
        "/\\\\ now = {now}\\n/\\\\ queue = <<>>\\n/\\\\ place = <<\\\"{place}\\\">>\\n/\\\\ answer = <<\\\"go\\\">>\\n\
         /\\\\ token = <<FALSE>>\\n/\\\\ left = <<{left}>>\\n/\\\\ wait = <<{free}>>\\n/\\\\ wakes = <<>>\\n\
         /\\\\ evals = <<<<>>>>\\n/\\\\ thunk = <<\\\"new\\\">>\\n/\\\\ full = <<<<0, 0>>>>\\n/\\\\ readers = <<<<>>>>\\n\
         /\\\\ takes = <<<<>>>>\\n/\\\\ puts = <<<<>>>>\\n/\\\\ got = {{}}\\n/\\\\ served = {{}}\\n\
         /\\\\ ended = \\\"{ended}\\\"\\n/\\\\ switches = 0"
    )
}

/// A graph of states, the first of which is the initial one, and transitions.
fn graph(states: &[String], transitions: &[(usize, usize, &str)]) -> Result<Graph, String> {
    let mut dot = "strict digraph DiskGraph {\n".to_owned();
    for (i, s) in states.iter().enumerate() {
        dot += &format!(
            "{i} [label=\"{s}\"{}]\n",
            if i == 0 { ",style = filled" } else { "" }
        );
    }
    for (from, to, action) in transitions {
        dot +=
            &format!("{from} -> {to} [label=\"{action}\",color=\"black\",fontcolor=\"black\"];\n");
    }
    Graph::read(dot.as_bytes())
}

/// The paths of the graph in a file, and how many steps they have.
fn paths(dir: &Dir, graph: &Graph) -> (PathBuf, usize) {
    let mut text = String::new();
    let counts = graph.write(&graph.plan().unwrap(), &mut text).unwrap();
    (dir.write("paths", &text), counts.steps)
}

fn harness() -> PathBuf {
    static PROGRAM: LazyLock<PathBuf> = LazyLock::new(|| DRIVE.link(&DRIVE.shim, "drive").unwrap());
    PROGRAM.clone()
}

#[test]
fn adr0475_i1_graph_with_one_transition_is_one_path() {
    let g = graph(
        &[state(1, "run", 1, "no"), state(1, "run", 1, "main")],
        &[(0, 1, "Ends")],
    )
    .unwrap();
    let dir = Dir::new();
    let (file, steps) = paths(&dir, &g);
    assert_eq!(steps, 1);
    assert_eq!(replay(&harness(), &file, false, 4).unwrap(), (1, 1));
}

#[test]
fn adr0475_i1_paths_without_a_transition_fail() {
    let states = [
        state(1, "run", 1, "no"),
        state(0, "run", 1, "no"),
        state(0, "run", 1, "main"),
    ];
    let g = graph(&states, &[(0, 1, "Yield"), (1, 2, "Ends")]).unwrap();
    let mut plan = g.plan().unwrap();
    plan.paths[0].pop();
    let e = g.write(&plan, &mut String::new()).unwrap_err();
    assert_eq!(e, "the paths have 1 of the 2 steps of the graph");
    // An action that the harness does not know is not left out either.
    let e = graph(&states, &[(0, 1, "Throws")])
        .unwrap()
        .plan()
        .err()
        .unwrap();
    assert!(e.contains("Throws"), "{e}");
}

#[test]
fn adr0475_i2_last_thread_alone_keeps_the_turn() {
    let states = [
        state(2, "run", 1, "no"),
        state(1, "system", 0, "no"),
        state(1, "run", 1, "no"),
        state(0, "run", 1, "no"),
        state(0, "run", 1, "main"),
    ];
    let transitions = [
        (0, 1, "CallSystem"),
        (1, 2, "SystemReturns"),
        (2, 3, "Yield"),
        (3, 4, "Ends"),
    ];
    let dir = Dir::new();
    let (file, steps) = paths(&dir, &graph(&states, &transitions).unwrap());
    assert_eq!(replay(&harness(), &file, false, 4).unwrap(), (1, steps));
}

#[test]
fn adr0475_i2_wrong_state_shows_the_step_and_both_states() {
    let states = [state(1, "run", 1, "no"), state(0, "park", 1, "no")];
    let dir = Dir::new();
    let (file, _) = paths(&dir, &graph(&states, &[(0, 1, "Yield")]).unwrap());
    let e = replay(&harness(), &file, false, 4).unwrap_err();
    assert!(e.contains("path 0: step 1/1 Yield(1)"), "{e}");
    assert!(
        e.contains("code now=1 queue= 1:run/0/0") && e.contains("model now=1 queue= 1:park/0/0"),
        "{e}"
    );
}

#[test]
fn adr0475_i3_empty_graph_or_log_fails() {
    assert!(Graph::read("strict digraph DiskGraph {\n}\n".as_bytes()).is_err());
    let g = graph(&[state(1, "run", 1, "no")], &[]).unwrap();
    let e = g.write(&g.plan().unwrap(), &mut String::new()).unwrap_err();
    assert_eq!(e, "the graph has no transition");
    let dir = Dir::new();
    assert!(replay(&harness(), &dir.write("none", ""), false, 4).is_err());
    let e = replay(&harness(), &dir.write("zero", "0 1 1 2\n\0"), false, 4).unwrap_err();
    assert!(e.contains("no path"), "{e}");
    let map = map::read(&text("formal/HaskellThreads.map.tsv")).unwrap();
    assert_eq!(
        Events::read("", &map, None, 10).err().unwrap(),
        "the log is empty"
    );
}

#[test]
fn adr0475_i4_log_with_a_function_that_is_not_in_the_map_fails() {
    let sizes = Sizes {
        threads: 2,
        mvars: 1,
        thunks: 1,
        ops: 2,
    };
    let (text_of_log, code) = log(
        &harness(),
        Some(sizes),
        Run {
            seed: 1,
            ..Run::default()
        },
    );
    assert_eq!(code, Some(0), "{text_of_log}");
    let mut map = map::read(&text("formal/HaskellThreads.map.tsv")).unwrap();
    assert!(
        Events::read(&text_of_log, &map, Some(sizes), 1000)
            .unwrap()
            .events
            .len()
            > 3
    );
    map.remove(&("function".to_owned(), "t_hold_delta".to_owned()))
        .unwrap();
    let e = Events::read(&text_of_log, &map, Some(sizes), 1000)
        .err()
        .unwrap();
    assert!(
        e.contains("the map does not have the function t_hold_delta"),
        "{e}"
    );
}

fn check_map(change: impl Fn(&str) -> String, threads_c: &str) -> Result<(), String> {
    let map = map::read(&change(&text("formal/HaskellThreads.map.tsv")))?;
    map::check(&map, threads_c, &text(MODEL))
}

#[test]
fn adr0475_i5_map_has_what_threads_c_has() {
    check_map(str::to_owned, &text(THREADS_C)).unwrap();
}

#[test]
fn adr0475_i5_new_or_missing_name_fails() {
    let c = text(THREADS_C);
    let edit = |old: &str, new: &str| {
        assert!(c.contains(old), "{old}");
        check_map(str::to_owned, &c.replace(old, new)).unwrap_err()
    };
    let e = edit("    T_RUNS,", "    T_RUNS, T_NEW,");
    assert_eq!(e, "the place T_NEW is not in the map\n");
    let e = edit("static int64_t t_last_number = 1;", "");
    assert_eq!(e, "the variable t_last_number is not in threads.c\n");
    let e = edit("    int64_t handle;", "    int64_t handle, *more;");
    assert_eq!(e, "the field more is not in the map\n");
    let e = edit(
        "static void t_leave(void) {",
        "static void t_leave(void) {\n    pthread_mutex_lock(&t_lock);",
    );
    assert_eq!(e, "the function t_leave is not in the map\n");

    let row = "place\tT_RUNS\tplace\t\"run\"\n";
    let e = check_map(|m| m.to_owned() + row, &c).unwrap_err();
    assert!(e.contains("T_RUNS is there twice"), "{e}");
    let e = check_map(|m| m.to_owned() + &row.replace("T_RUNS", "T_OLD"), &c).unwrap_err();
    assert_eq!(e, "the place T_OLD is not in threads.c\n");
    let e = check_map(|m| m.replace("\tTake, Put,", "\tGrab, Put,"), &c).unwrap_err();
    assert!(
        e.contains("Grab, which the map has for t_unpark, is not in the model"),
        "{e}"
    );
    let e = check_map(|m| m.replace("no handles (ADR 0475)", "no handles"), &c).unwrap_err();
    assert!(e.contains("no ADR says why"), "{e}");
}

#[test]
fn adr0475_a4_map_from_before_the_safepoints_fails() {
    let new = [
        "rt_safepoint",
        "t_delay",
        "t_hold_delta",
        "t_raise_pending",
        "t_set_mask",
        "t_throw_to",
        "T_DELAY",
        "T_THROW_WAIT",
        "os",
        "interrupted",
        "pend_head",
        "pend_tail",
        "waiting_send",
        "waiting_target",
    ];
    let old = |m: &str| {
        let rows = m
            .lines()
            .filter(|l| !new.contains(&l.split('\t').nth(1).unwrap()));
        rows.map(|l| format!("{l}\n")).collect::<String>()
    };
    let e = check_map(old, &text(THREADS_C)).unwrap_err();
    for name in [
        "place T_DELAY",
        "place T_THROW_WAIT",
        "function rt_safepoint",
    ] {
        assert!(
            e.contains(&format!("the {name} is not in the map\n")),
            "{e}"
        );
    }
    assert_eq!(e.lines().count(), new.len(), "{e}");
}

#[test]
fn adr0475_i6_normal_program_has_no_harness() {
    // `shim` is what mimoid gives to every C compiler.
    assert!(DRIVE.shim.contains("static int64_t t_park("));
    for name in ["r_lock", "r_unlock", "r_safepoint", "shim_main", "R_LOG"] {
        assert!(!DRIVE.shim.contains(name), "{name}");
        let harness = text("languages/haskell/tests/adr0475/before.h")
            + &text("languages/haskell/tests/adr0475/after.c");
        assert!(harness.contains(name), "{name}");
    }
}

#[test]
fn adr0475_i7_path_without_an_end_stops() {
    // Nothing gives the turn to the thread that returns from the system.
    let shim = DRIVE.shim.replace(
        "        t_leave();\n        t_self->place = T_SYSTEM;\n",
        "        for (;;) pause();\n",
    );
    assert_ne!(shim, DRIVE.shim);
    let shim = shim.replace(
        "    if (t_count > 1) {\n        for (;;)",
        "    {\n        for (;;)",
    );
    let program = DRIVE.link(&shim, "stuck").unwrap();
    let states = [
        state(1, "run", 1, "no"),
        state(0, "system", 0, "no"),
        state(0, "run", 1, "no"),
    ];
    let dir = Dir::new();
    let (file, _) = paths(
        &dir,
        &graph(&states, &[(0, 1, "CallSystem"), (1, 2, "SystemReturns")]).unwrap(),
    );
    let e = replay(&program, &file, false, 1).unwrap_err();
    assert!(
        e.contains("step 1/2 CallSystem(1): the path does not end, seconds 1"),
        "{e}"
    );
}

#[test]
fn adr0475_i8_no_tlc_fails() {
    let e = Tlc::find_in(None, Some("/nowhere".into())).err().unwrap();
    assert!(
        e.contains("TLC 2.19 is not installed: there is no tlc in PATH"),
        "{e}"
    );
    let e = Tlc::find_in(Some("/nowhere/tla2tools.jar".into()), None)
        .err()
        .unwrap();
    assert!(e.contains("/nowhere/tla2tools.jar is not a file"), "{e}");
    // The script fails too, and before it builds anything.
    let out = Command::new("/bin/sh")
        .arg(root().join("scripts/ci/check-threads-model.sh"))
        .env_remove("TLA2TOOLS_JAR")
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let e = String::from_utf8_lossy(&out.stderr);
    assert!(e.contains("TLC 2.19 is not installed"), "{e}");
}

/// What `needs-build.sh` prints for a change of this file alone.
fn needs(mode: &str, path: &str) -> String {
    use std::io::Write as _;
    let mut sh = Command::new("sh")
        .arg(root().join("scripts/ci/needs-build.sh"))
        .arg(mode)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(sh.stdin.take().unwrap(), "{path}").unwrap();
    String::from_utf8(sh.wait_with_output().unwrap().stdout)
        .unwrap()
        .trim()
        .to_owned()
}

#[test]
fn adr0475_i9_change_of_an_input_starts_the_check() {
    let all = [
        "languages/common/src/threads.c",
        "languages/common/src/sleep.c",
        "languages/common/src/cli.rs",
        "languages/haskell/lib/GHC/Internal/Conc.hs",
        "formal/HaskellThreads.tla",
        "formal/HaskellThreads.cfg",
        "formal/HaskellThreads.map.tsv",
        "formal/HaskellThreadsTrace.tla",
        "languages/haskell/tests/adr0475/after.c",
        "languages/haskell/tests/adr0475.rs",
        "languages/haskell/tests/lean/adr0475_tla.rs",
        "languages/haskell/tests/adr0216/thunks.hs",
        "scripts/ci/check-threads-model.sh",
        "scripts/ci/needs-build.sh",
        ".github/workflows/ci.yml",
        ".github/workflows/nightly.yml",
    ];
    for path in all {
        assert_eq!(needs("--formal", path), "true", "{path}");
        assert_eq!(needs("--threads-model", path), "true", "{path}");
    }
    for path in [
        "docs/roadmap.md",
        "crates/mimoid-native/src/lib.rs",
        "formal/ExprRangeSoundness.lean",
    ] {
        assert_eq!(needs("--threads-model", path), "false", "{path}");
    }
}

#[test]
fn adr0476_i2_pull_requests_replay_two_threads() {
    let ci = text(".github/workflows/ci.yml");
    assert!(ci.contains("check-threads-model.sh --threads 2\n"));
    assert!(!ci.contains("--threads 3"));
}

#[test]
fn adr0476_i3_every_night_replays_three_threads() {
    assert!(text(".github/workflows/nightly.yml").contains("check-threads-model.sh --threads 3\n"));
}
