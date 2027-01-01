//! Root ADR 0250, I3 and I8 to I10: the functions of the library that read a reference and then
//! write it are not split by a safepoint, and those that clean up do so once. The programs are in
//! `adr0250/*.hs`. They also run with `T_YIELD_ALWAYS`, where every safepoint gives the turn away
//! (A4). They are not in `adr0250.rs`, because they keep all cores busy and some tests there have
//! short time limits.

use mimoid::frontend_ir::FrontendExpr;
use mimoid::link_frontend_modules;
use mimoid_hs::program::compile_program;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "mimoid_hs_adr0250_turns_{}_{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Compiles `source`, a path below `tests`, with `mimoid-hs`, runs it in an empty directory, and
/// returns the exit code, the standard output and the standard error. With `always`, every
/// safepoint outside `prim'holdTurn` gives the turn to the next thread.
fn run_file(source: &str, always: bool) -> (Option<i32>, String, String) {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new();
    let exe = dir.0.join("main");
    let mut compiler = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"));
    compiler
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join(source),
        )
        .arg("-o")
        .arg(&exe);
    if always {
        let cc = dir.0.join("cc.sh");
        fs::write(
            &cc,
            "#!/bin/sh\nexec cc -DT_YIELD_ALWAYS -DT_CHECK_TURN \"$@\"\n",
        )
        .expect("write cc");
        fs::set_permissions(&cc, fs::Permissions::from_mode(0o755)).expect("chmod");
        compiler.env("CC", cc);
    }
    let built = compiler.output().expect("mimoid-hs");
    assert!(built.status.success(), "{source}: {built:?}");
    let mut child = Command::new(&exe)
        .current_dir(&dir.0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let start = Instant::now();
    while child.try_wait().expect("try_wait").is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            child.kill().expect("kill");
            panic!("{source}: {:?}", child.wait_with_output());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let out = child.wait_with_output().expect("wait_with_output");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn assert_runs(source: &str, expected: &str) {
    for always in [true, false] {
        assert_eq!(
            run_file(source, always),
            (Some(0), expected.to_owned(), String::new()),
            "{source}, always: {always}"
        );
    }
}

/// A value of an `MVar` goes to exactly one thread (ADR 0216 I3).
#[test]
fn adr0250_i8_mvar_updates_are_not_split() {
    assert_runs("adr0250/mvar.hs", include_str!("adr0250/mvar.out"));
}

#[test]
fn adr0250_i8_library_updates_are_not_split() {
    assert_runs("adr0250/updates.hs", include_str!("adr0250/updates.out"));
}

#[test]
fn adr0250_i9_interrupted_waits_lose_no_value() {
    assert_runs("adr0250/cancel.hs", include_str!("adr0250/cancel.out"));
}

/// The functions that mask have the same state of the mask in each part as in GHC.
#[test]
fn adr0250_i3_library_masks_match_ghc() {
    assert_runs("adr0250/masks.hs", include_str!("adr0250/masks.out"));
}

/// An exception of another thread at any place leaves no `MVar` empty, no cleanup undone, and no
/// transaction open (ADR 0251 I6).
#[test]
fn adr0250_i10_exceptions_leave_nothing_undone() {
    assert_runs("adr0250/cleanup.hs", include_str!("adr0250/cleanup.out"));
}

/// The programs of ADR 0216 whose output does not depend on when the turn passes.
#[test]
fn adr0250_a4_threads_work_when_every_safepoint_yields() {
    for (source, expected) in [
        ("adr0216/order.hs", include_str!("adr0216/order.out")),
        ("adr0216/atomic.hs", include_str!("adr0216/atomic.out")),
        ("adr0216/state.hs", include_str!("adr0216/state.out")),
        ("adr0216/thunks.hs", include_str!("adr0216/thunks.out")),
        (
            "adr0216/processes.hs",
            include_str!("adr0216/processes.out"),
        ),
        ("adr0216/pipes.hs", include_str!("adr0216/pipes.out")),
    ] {
        assert_eq!(
            run_file(source, true),
            (Some(0), expected.to_owned(), String::new()),
            "{source}"
        );
    }
}

/// Without a second thread, `prim'holdTurn` is the action itself and costs nothing (I1).
#[test]
fn adr0250_i1_one_thread_does_not_hold_the_turn() {
    for (fork, holds) in [("", false), ("  _ <- forkIO (return ())\n", true)] {
        let source = format!(
            "module Main where\nimport Control.Concurrent\n\nmain :: IO ()\nmain = do\n{fork}  \
             newMVar 'a' >>= takeMVar >>= print\n"
        );
        let mods = compile_program(&[(Path::new("Main.hs"), &source)]).expect("compile Haskell");
        let module = link_frontend_modules(&mods).expect("link");
        let hold = module
            .funcs
            .iter()
            .find(|f| f.name.ends_with("holdTurn"))
            .expect("prim'holdTurn");
        assert_eq!(!matches!(hold.body, FrontendExpr::Var(_)), holds);
    }
}

/// Without a second thread, the functions that mask are those without a mask (I1).
#[test]
fn adr0250_i1_one_thread_does_not_mask() {
    for (fork, masks) in [("", false), ("  _ <- forkIO (return ())\n", true)] {
        let source = format!(
            "module Main where\nimport Control.Concurrent\n\nmain :: IO ()\nmain = do\n{fork}  \
             newMVar 'a' >>= \\m -> modifyMVar_ m return\n"
        );
        let mods = compile_program(&[(Path::new("Main.hs"), &source)]).expect("compile Haskell");
        let module = link_frontend_modules(&mods).expect("link");
        let replaced = module
            .funcs
            .iter()
            .any(|f| f.name.contains("modifyMVar") && f.name.ends_with("_plain"));
        assert_eq!(replaced, masks);
    }
}
