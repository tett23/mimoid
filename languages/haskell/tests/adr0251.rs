//! Focused end-to-end tests for root ADR 0251 (`STM`).

use mimoid::{TargetTriple, link_frontend_modules};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::compile_to_host_native_exe;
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
        let dir =
            std::env::temp_dir().join(format!("mimoid_hs_adr0251_{}_{seq}", std::process::id()));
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

fn run_hs(source: &str, timeout: Duration) -> (i32, String, String, Duration) {
    let dir = Dir::new();
    let mods = compile_program(&[(Path::new("Main.hs"), source)]).expect("compile Haskell");
    let module = link_frontend_modules(&mods).expect("link");
    let exe = dir.0.join("main");
    compile_to_host_native_exe(&module, native_target(), false, &exe).expect("compile native exe");

    let start = Instant::now();
    let mut child = Command::new(&exe)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            let out = child.wait_with_output().expect("wait_with_output");
            return (
                status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stdout).into_owned(),
                String::from_utf8_lossy(&out.stderr).into_owned(),
                start.elapsed(),
            );
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            panic!("test timed out after {timeout:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn adr0251_i1_i3_transactions_are_atomic() {
    let src = r#"module Main where
import Control.Concurrent
import Control.Concurrent.STM
import Control.Monad (replicateM, replicateM_)

main :: IO ()
main = do
  -- 10 threads x 1,000 modifyTVar' = 10000
  counter <- newTVarIO (0 :: Int)
  dones <- replicateM 10 newEmptyMVar
  mapM_ (\d -> forkIO (replicateM_ 1000 (atomically (modifyTVar' counter (+ 1))) >> putMVar d ())) dones
  mapM_ takeMVar dones
  readTVarIO counter >>= print

  -- Read-after-write within same transaction
  x <- newTVarIO (10 :: Int)
  r <- atomically (writeTVar x 42 >> readTVar x)
  print r

  -- Invariant a + b == 0 across concurrent updates
  a <- newTVarIO (0 :: Int)
  b <- newTVarIO (0 :: Int)
  wDones <- replicateM 4 newEmptyMVar
  mapM_ (\d -> forkIO (replicateM_ 500 (atomically $ do
    modifyTVar' a (+ 1)
    modifyTVar' b (\v -> v - 1)) >> putMVar d ())) wDones
  s <- atomically (do va <- readTVar a; vb <- readTVar b; return (va + vb))
  mapM_ takeMVar wDones
  va <- readTVarIO a
  vb <- readTVarIO b
  print s
  print (va + vb)
  print va
"#;
    let (code, stdout, stderr, _elapsed) = run_hs(src, Duration::from_secs(15));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout, "10000\n42\n0\n0\n2000\n");
}

#[test]
fn adr0251_i5_discarded_branches_leave_no_writes() {
    let src = r#"module Main where
import Control.Concurrent.STM
import Control.Exception

main :: IO ()
main = do
  -- orElse rolls back left writes on retry
  a <- newTVarIO (0 :: Int)
  r1 <- atomically ((writeTVar a 1 >> retry) `orElse` readTVar a)
  print r1
  readTVarIO a >>= print

  -- throwSTM rolls back writes and propagates
  b <- newTVarIO (0 :: Int)
  r2 <- try (atomically (writeTVar b 99 >> throwSTM (userError "boom"))) :: IO (Either IOException ())
  print (case r2 of Left _ -> True; Right _ -> False)
  readTVarIO b >>= print

  -- catchSTM rolls back only body's writes; handler's writes persist
  c <- newTVarIO (0 :: Int)
  d <- newTVarIO (0 :: Int)
  atomically $ catchSTM
    (writeTVar c 1 >> writeTVar d 1 >> throwSTM (userError "inner"))
    (\e -> let _ = e :: IOException in writeTVar d 7)
  readTVarIO c >>= print
  readTVarIO d >>= print

  -- orElse does not swallow exceptions thrown by left branch
  r3 <- try (atomically (throwSTM (userError "left") `orElse` return (1 :: Int))) :: IO (Either IOException Int)
  print (case r3 of Left e -> show e; Right n -> show n)

  -- Overwriting an unevaluated failing write does not throw
  u <- newTVarIO (0 :: Int)
  atomically (writeTVar u (error "never") >> writeTVar u 55)
  readTVarIO u >>= print
"#;
    let (code, stdout, stderr, _elapsed) = run_hs(src, Duration::from_secs(10));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout, "0\n0\nTrue\n0\n0\n7\n\"user error (left)\"\n55\n");
}

#[test]
fn adr0251_i4_i7_retry_wakeup_queues_and_control_exceptions() {
    let src = r#"module Main where
import Control.Concurrent
import Control.Concurrent.STM
import Control.Exception

main :: IO ()
main = do
  -- orElse both retry, left's TVar changes -> wakes and returns left
  left <- newTVarIO (0 :: Int)
  right <- newTVarIO (0 :: Int)
  _ <- forkIO (threadDelay 30000 >> atomically (writeTVar left 123))
  r1 <- atomically $
    (do v <- readTVar left; check (v > 0); return ("left:" ++ show v))
    `orElse`
    (do v <- readTVar right; check (v > 0); return ("right:" ++ show v))
  putStrLn r1

  -- catchSTM must not catch Prim'Retry even with SomeException
  r2 <- atomically $
    catchSTM retry (\(_ :: SomeException) -> return "handler") `orElse` return "outer"
  putStrLn r2

  -- Empty-read retry throws BlockedIndefinitelyOnSTM
  r3 <- try (atomically retry) :: IO (Either BlockedIndefinitelyOnSTM ())
  print (case r3 of Left e -> show e; Right () -> "ok")

  -- TQueue FIFO
  q <- newTQueueIO
  atomically (writeTQueue q (1 :: Int) >> writeTQueue q 2 >> writeTQueue q 3)
  xs <- atomically (do a <- readTQueue q; b <- readTQueue q; c <- readTQueue q; return [a, b, c])
  print xs

  -- TMVar handoff
  mv <- newEmptyTMVarIO
  _ <- forkIO (atomically (putTMVar mv (77 :: Int)))
  atomically (takeTMVar mv) >>= print

  -- TChan FIFO
  ch <- newTChanIO
  atomically (writeTChan ch (10 :: Int) >> writeTChan ch 20)
  ys <- atomically (do a <- readTChan ch; b <- readTChan ch; return [a, b])
  print ys

  -- registerDelay wakes retry
  done <- registerDelay 25000
  atomically (readTVar done >>= check)
  putStrLn "delay_ok"
"#;
    let (code, stdout, stderr, elapsed) = run_hs(src, Duration::from_secs(10));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        stdout,
        "left:123\nouter\n\"thread blocked indefinitely in an STM transaction\"\n[1,2,3]\n77\n[10,20]\ndelay_ok\n"
    );
    assert!(elapsed < Duration::from_secs(5), "took {elapsed:?}");
}

#[test]
fn adr0251_i6_nested_atomically_and_async_interrupt() {
    let src = r#"module Main where
import Control.Concurrent
import Control.Concurrent.STM
import Control.Exception
import Data.IORef
import GHC.Internal.STM (unsafeIOToSTM)
import System.Timeout

main :: IO ()
main = do
  -- Nested atomically throws GHC-compatible ErrorCall, and subsequent atomically still works
  tv <- newTVarIO (1 :: Int)
  rNested <- try (atomically (readTVar tv >> unsafeIOToSTM (atomically (readTVar tv)))) :: IO (Either ErrorCall Int)
  case rNested of
    Left e -> putStrLn (show e)
    Right n -> print n
  atomically (readTVar tv) >>= print

  -- timeout interrupts retry
  never <- newTVarIO (0 :: Int)
  rt <- timeout 40000 (atomically (readTVar never >>= \v -> check (v > 0)))
  print rt

  -- killThread skips SomeException catchSTM handler and leaves TVar untouched
  started <- newEmptyMVar
  ranHandler <- newIORef False
  target <- newTVarIO (0 :: Int)
  tid <- forkIO $ do
    catch
      (atomically $ catchSTM
        (do
          writeTVar target 99
          unsafeIOToSTM (putMVar started ())
          v <- readTVar never
          check (v > 0))
        (\(_ :: SomeException) -> unsafeIOToSTM (writeIORef ranHandler True)))
      (\(_ :: AsyncException) -> return ())
  takeMVar started
  threadDelay 30000
  killThread tid
  threadDelay 20000
  readIORef ranHandler >>= print
  readTVarIO target >>= print
"#;
    let (code, stdout, stderr, elapsed) = run_hs(src, Duration::from_secs(10));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        stdout,
        "Control.Concurrent.STM.atomically was nested\n1\nNothing\nFalse\n0\n"
    );
    assert!(elapsed < Duration::from_secs(5), "took {elapsed:?}");
}
