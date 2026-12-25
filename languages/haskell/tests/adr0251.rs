//! ADR 0251: `STM`. The programs are in `adr0251/*.hs`, and `adr0251/*.out` is what they print
//! with GHC 9.10.3 and stm 2.5.3.1.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{TargetTriple, link_frontend_modules};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::compile_to_host_native_exe;
use mimoid_lang_common::harness::assert_wasip1;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Files of their own, which end with the value.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let name = format!("mimoid_hs_adr0251_{}_{seq}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn native_target() -> TargetTriple {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(target_arch = "aarch64") {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    }
}

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[(Path::new("Main.hs"), src)]).expect("compile Haskell")
}

/// Runs a program, which must end in a minute.
fn run(src: &str) -> Output {
    let dir = Dir::new();
    let module = link_frontend_modules(&compile(src)).expect("link");
    let exe = dir.0.join("main");
    compile_to_host_native_exe(&module, native_target(), true, &exe).expect("link");
    let (out, err) = (dir.0.join("out"), dir.0.join("err"));
    let mut child = Command::new(exe)
        .stdin(Stdio::null())
        .stdout(fs::File::create(&out).expect("create"))
        .stderr(fs::File::create(&err).expect("create"))
        .spawn()
        .expect("run");
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait") {
            break status;
        }
        if start.elapsed() > Duration::from_secs(60) {
            child.kill().expect("kill");
            child.wait().expect("wait");
            panic!("the program did not end");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    Output {
        status,
        stdout: fs::read(out).expect("read"),
        stderr: fs::read(err).expect("read"),
    }
}

fn assert_runs(src: &str, expected: &str) {
    let out = run(src);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{stderr}");
    assert_eq!((out.status.code(), stderr.as_ref()), (Some(0), ""));
}

const PRELUDE: &str = "
import Control.Concurrent
import Control.Concurrent.STM
import Control.Exception
import Control.Monad
import System.IO.Unsafe (unsafePerformIO)
";

/// Runs `body` as the block of `main`.
fn assert_main(body: &str, expected: &str) {
    assert_runs(
        &format!("{PRELUDE}\nmain :: IO ()\nmain = do\n{body}"),
        expected,
    );
}

/// Also I4, I5 and I6: threads that wait are woken once, and those that nothing wakes end.
#[test]
fn adr0251_i1_i3_transactions_are_atomic() {
    assert_runs(
        include_str!("adr0251/threads.hs"),
        include_str!("adr0251/threads.out"),
    );
}

#[test]
fn adr0251_i2_transactions_see_one_moment() {
    assert_runs(
        include_str!("adr0251/moment.hs"),
        include_str!("adr0251/moment.out"),
    );
}

#[test]
fn adr0251_i3_queues_deliver_in_order() {
    assert_runs(
        include_str!("adr0251/queues.hs"),
        include_str!("adr0251/queues.out"),
    );
}

/// The order in which the threads began to wait, whichever variable they wait for.
#[test]
fn adr0251_i4_waiters_are_woken() {
    assert_main(
        "  vars <- replicateM 3 (newTVarIO False)
  order <- newMVar []
  forM_ [(1, 2), (2, 0), (3, 1), (4, 0)] (\\(n, v) -> do
    _ <- forkIO (do
      atomically (readTVar (vars !! v) >>= check)
      modifyMVar_ order (return . (n :)))
    yield)
  atomically (mapM_ (`writeTVar` True) vars)
  replicateM_ 4 yield
  readMVar order >>= print . reverse . (id :: [Int] -> [Int])
",
        "[1,2,3,4]\n",
    );
}

/// The operations in one thread. Also I3 and I7.
#[test]
fn adr0251_i5_discarded_branches_leave_no_writes() {
    assert_runs(
        include_str!("adr0251/behaviour.hs"),
        include_str!("adr0251/behaviour.out"),
    );
}

#[test]
fn adr0251_i6_failed_transactions_leave_nothing() {
    assert_main(
        "  v <- newTVarIO (1 :: Int)
  r <- try (atomically (writeTVar v 2 >> throwSTM (ErrorCall \"no\"))) :: IO (Either ErrorCall ())
  print r
  s <- try (atomically (writeTVar v 3 >> evaluated (error \"value\"))) :: IO (Either ErrorCall ())
  print s
  atomically (readTVar v) >>= print
  w <- try (atomically (readTVar v >>= check . (> 1))) :: IO (Either BlockedIndefinitelyOnSTM ())
  print w
  atomically (writeTVar v 4 >> readTVar v) >>= print
  where evaluated x = x `seq` return ()
",
        "Left no\nLeft value\n1\nLeft thread blocked indefinitely in an STM transaction\n4\n",
    );
}

/// A handler of all exceptions gets neither that of `retry` nor that of a transaction that
/// begins again.
#[test]
fn adr0251_i7_control_exceptions_are_hidden() {
    assert_main(
        "  a <- newTVarIO (0 :: Int)
  b <- newTVarIO (0 :: Int)
  gate <- newEmptyMVar
  out <- newEmptyMVar
  let s = unsafePerformIO (takeMVar gate) :: Int
  _ <- forkIO (evaluate s >> return ())
  yield
  _ <- forkIO (atomically (catchSTM
    (readTVar a >>= \\x -> when (s == 1) (return ()) >> readTVar b >>= \\y -> return (show (x, y)))
    (\\e -> return (\"handler \" ++ show (e :: SomeException)))) >>= putMVar out)
  yield
  atomically (writeTVar a 1 >> writeTVar b 1)
  putMVar gate 1
  takeMVar out >>= putStrLn
  r <- atomically (catchSTM retry (\\e -> return (show (e :: SomeException))) `orElse` return \"right\")
  putStrLn r
",
        "(1,1)\nright\n",
    );
}

#[test]
fn adr0251_i4_stm_works_on_wasm() {
    let mods = compile(include_str!("adr0251/wasm.hs"));
    assert_wasip1(&mods, include_str!("adr0251/wasm.out"));
}

/// `mkWeakTVar` is not there, and says so.
#[test]
fn adr0251_i7_names_that_are_left_out_are_errors() {
    let src = "import Control.Concurrent.STM.TVar (mkWeakTVar)\nmain :: IO ()\nmain = return ()\n";
    let error = compile_program(&[(Path::new("Main.hs"), src)]).expect_err("no such name");
    assert!(error.contains("mkWeakTVar"), "{error}");
}
