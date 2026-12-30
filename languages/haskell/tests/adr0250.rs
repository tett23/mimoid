//! Focused Stage 2 tests for root ADR 0250:
//! - `throwTo` / `killThread` interrupting pure spinning threads and running `finally`,
//! - `mask` / `mask_` deferring async exception delivery until unmasked,
//! - `uninterruptibleMask_` suppressing interruption even in blocking `takeMVar`,
//! - `catch` preserving/restoring `MaskingState`,
//! - `forkIOWithUnmask` passing an unmask function and self-`throwTo` throwing under mask,
//! - `throwTo` interrupting `threadDelay`.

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
            std::env::temp_dir().join(format!("mimoid_hs_adr0250_{}_{seq}", std::process::id()));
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
fn adr0250_stage2_throw_to_interrupts_pure_spin_and_runs_finally() {
    let src = r#"{-# LANGUAGE BangPatterns #-}
module Main where
import Control.Concurrent
import Control.Exception

spin :: Int -> Int
spin !n = spin (n + 1)

main :: IO ()
main = do
  started <- newEmptyMVar
  cleaned <- newEmptyMVar
  tid <- forkIO $
    finally
      (putMVar started () >> (spin 0 `seq` return ()))
      (putMVar cleaned True)
  takeMVar started
  threadDelay 40000
  killThread tid
  ok <- takeMVar cleaned
  print ok
"#;
    let (code, stdout, stderr, elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout, "True\n");
    assert!(elapsed < Duration::from_secs(4), "took {elapsed:?}");
}

#[test]
fn adr0250_stage2_mask_defers_delivery_until_unmasked() {
    let src = r#"module Main where
import Control.Concurrent
import Control.Exception
import Data.IORef

main :: IO ()
main = do
  started <- newEmptyMVar
  release <- newEmptyMVar
  logRef <- newIORef ([] :: [String])
  done <- newEmptyMVar
  let record s = modifyIORef' logRef (s :)
  tid <- forkIO $ do
    catch
      (mask_ $ do
        putMVar started ()
        -- Yield/wait until killThread is queued while masked.
        _ <- takeMVar release
        record "after_wait_masked"
        s <- getMaskingState
        record (show s))
      (\e -> record ("caught:" ++ show (e :: AsyncException)))
    putMVar done ()
  takeMVar started
  -- Queue release after killThread has entered wait while target is masked.
  _ <- forkIO (threadDelay 20000 >> putMVar release ())
  killThread tid
  takeMVar done
  xs <- readIORef logRef
  mapM_ putStrLn (reverse xs)
"#;
    let (code, stdout, stderr, _elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout, "caught:thread killed\n");
}

#[test]
fn adr0250_stage2_mask_allows_full_mvar_take_and_delivers_on_exit() {
    let src = r#"{-# LANGUAGE BangPatterns #-}
module Main where
import Control.Concurrent
import Control.Exception
import Data.IORef

busy :: Int -> Int
busy 0 = 0
busy !n = busy (n - 1)

main :: IO ()
main = do
  started <- newEmptyMVar
  release <- newMVar ()
  logRef <- newIORef ([] :: [String])
  done <- newEmptyMVar
  let record s = modifyIORef' logRef (s :)
  tid <- forkIO $ do
    catch
      (mask_ $ do
        putMVar started ()
        -- Busy-wait (~100ms) while masked so killThread definitely arrives during mask_.
        _ <- evaluate (busy 50000000)
        record "after_spin_masked"
        s <- getMaskingState
        record (show s)
        -- Value-present takeMVar must succeed without delivering async exception under mask.
        _ <- takeMVar release
        record "took_full_mvar")
      (\e -> record ("caught:" ++ show (e :: AsyncException)))
    putMVar done ()
  takeMVar started
  threadDelay 10000
  killThread tid
  takeMVar done
  xs <- readIORef logRef
  mapM_ putStrLn (reverse xs)
"#;
    let (code, stdout, stderr, _elapsed) = run_hs(src, Duration::from_secs(10));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        stdout,
        "after_spin_masked\nMaskedInterruptible\ntook_full_mvar\ncaught:thread killed\n"
    );
}

#[test]
fn adr0250_stage2_uninterruptible_mask_suppresses_blocking_interruption() {
    let src = r#"module Main where
import Control.Concurrent
import Control.Exception
import Data.IORef

main :: IO ()
main = do
  gate <- newEmptyMVar
  started <- newEmptyMVar
  done <- newEmptyMVar
  logRef <- newIORef ([] :: [String])
  let record s = modifyIORef' logRef (s :)
  tid <- forkIO $ do
    catch
      (uninterruptibleMask_ $ do
        putMVar started ()
        s <- getMaskingState
        record (show s)
        takeMVar gate
        record "passed_blocking_take")
      (\e -> record ("caught:" ++ show (e :: AsyncException)))
    putMVar done ()
  takeMVar started
  -- Unblock gate after killThread is queued while target is blocked in uninterruptibleMask_.
  _ <- forkIO (threadDelay 80000 >> putMVar gate ())
  killThread tid
  takeMVar done
  xs <- readIORef logRef
  mapM_ putStrLn (reverse xs)
"#;
    let (code, stdout, stderr, _elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        stdout,
        "MaskedUninterruptible\npassed_blocking_take\ncaught:thread killed\n"
    );
}

#[test]
fn adr0250_stage2_catch_preserves_and_restores_mask() {
    let src = r#"module Main where
import Control.Concurrent
import Control.Exception

main :: IO ()
main = do
  -- Ensure safepoint/thread runtime is active (masking state is tracked when threads are enabled).
  d <- newEmptyMVar
  _ <- forkIO (putMVar d ())
  takeMVar d
  m0 <- getMaskingState
  print m0
  catch
    (throwIO (userError "boom"))
    (\e -> do
      let _ = e :: IOException
      m1 <- getMaskingState
      print m1)
  m2 <- getMaskingState
  print m2
  mask $ \restore -> do
    m3 <- getMaskingState
    print m3
    m4 <- restore getMaskingState
    print m4
    mask $ \restore2 -> do
      m5 <- getMaskingState
      print m5
      m6 <- restore2 getMaskingState
      print m6
  m7 <- getMaskingState
  print m7
"#;
    let (code, stdout, stderr, _elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        stdout,
        "Unmasked\nMaskedInterruptible\nUnmasked\nMaskedInterruptible\nUnmasked\nMaskedInterruptible\nMaskedInterruptible\nUnmasked\n"
    );
}

#[test]
fn adr0250_stage2_fork_io_with_unmask_and_self_throw() {
    let src = r#"module Main where
import Control.Concurrent
import Control.Exception

main :: IO ()
main = do
  done <- newEmptyMVar
  mask_ $ do
    _ <- forkIOWithUnmask $ \unmask -> do
      mInherited <- getMaskingState
      print mInherited
      mUnmasked <- unmask getMaskingState
      print mUnmasked
      putMVar done ()
    takeMVar done
  -- Self throwTo must deliver immediately even inside uninterruptibleMask_.
  r <- try (uninterruptibleMask_ (myThreadId >>= \me -> throwTo me (userError "self")))
  case r of
    Left e -> print (e :: IOException)
    Right () -> putStrLn "unexpected ok"
"#;
    let (code, stdout, stderr, _elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout, "MaskedInterruptible\nUnmasked\nuser error (self)\n");
}

#[test]
fn adr0250_stage2_throw_to_interrupts_thread_delay() {
    let src = r#"module Main where
import Control.Concurrent
import Control.Exception

main :: IO ()
main = do
  started <- newEmptyMVar
  done <- newEmptyMVar
  tid <- forkIO $ do
    catch
      (putMVar started () >> threadDelay 10000000 >> putStrLn "slept")
      (\e -> putStrLn ("interrupted:" ++ show (e :: AsyncException)))
    putMVar done ()
  takeMVar started
  threadDelay 40000
  killThread tid
  takeMVar done
"#;
    let (code, stdout, stderr, elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout, "interrupted:thread killed\n");
    assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}");
}

#[test]
fn adr0250_stage3_timeout_zero_negative_and_in_time() {
    let src = r#"module Main where
import Data.IORef
import System.Timeout

main :: IO ()
main = do
  ran <- newIORef False
  r0 <- timeout 0 (writeIORef ran True >> return (1 :: Int))
  wasRun <- readIORef ran
  print r0
  print wasRun
  rNeg <- timeout (-1) (return (42 :: Int))
  print rNeg
  rOk <- timeout 500000 (return ("ok" :: String))
  print rOk
"#;
    let (code, stdout, stderr, elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout, "Nothing\nFalse\nJust 42\nJust \"ok\"\n");
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
}

#[test]
fn adr0250_stage3_timeout_interrupts_pure_spin_and_blocking_waits() {
    let src = r#"{-# LANGUAGE BangPatterns #-}
module Main where
import Control.Concurrent
import System.Timeout

spin :: Int -> Int
spin !n = spin (n + 1)

main :: IO ()
main = do
  rSpin <- timeout 50000 (spin 0 `seq` return (1 :: Int))
  print rSpin
  rDelay <- timeout 50000 (threadDelay 10000000 >> return (2 :: Int))
  print rDelay
  empty <- newEmptyMVar
  rMVar <- timeout 50000 (takeMVar (empty :: MVar Int))
  print rMVar
"#;
    let (code, stdout, stderr, elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout, "Nothing\nNothing\nNothing\n");
    assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}");
}

#[test]
fn adr0250_stage3_timeout_nested_and_rethrows_unrelated_and_async_hierarchy() {
    let src = r#"module Main where
import Control.Concurrent
import Control.Exception
import Data.IORef
import System.Timeout

main :: IO ()
main = do
  -- Inner timeout fires first: outer sees Just Nothing.
  rInner <- timeout 300000 (timeout 40000 (threadDelay 10000000 >> return (1 :: Int)))
  print rInner
  -- Outer timeout fires first: inner does not swallow outer's Timeout.
  rOuter <- timeout 40000 (timeout 300000 (threadDelay 10000000 >> return (1 :: Int)))
  print rOuter
  -- Unrelated exception propagates out of timeout.
  rErr <- try (timeout 500000 (throwIO (userError "unrelated"))) :: IO (Either IOException (Maybe Int))
  case rErr of
    Left e -> print e
    Right x -> print x
  -- Timeout is a SomeAsyncException and displays as <<timeout>>.
  seen <- newIORef ""
  _ <- timeout 40000 (catch (threadDelay 10000000) (\e -> writeIORef seen (show (e :: SomeAsyncException)) >> throwIO e))
  readIORef seen >>= putStrLn
"#;
    let (code, stdout, stderr, elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        stdout,
        "Just Nothing\nNothing\nuser error (unrelated)\n<<timeout>>\n"
    );
    assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}");
}

#[test]
fn adr0250_stage3_timeout_unique_tokens_and_from_exception() {
    let src = r#"module Main where
import Control.Exception
import Data.IORef
import System.Timeout

main :: IO ()
main = do
  r1 <- newIORef ()
  r2 <- newIORef ()
  let t1 = Timeout r1
      t2 = Timeout r2
  print (t1 == t1)
  print (t1 == t2)
  print (show t1)
  let se = toException t1
  print (case fromException se :: Maybe SomeAsyncException of Just _ -> True; Nothing -> False)
  print (case fromException se :: Maybe Timeout of Just t -> t == t1; Nothing -> False)
"#;
    let (code, stdout, stderr, elapsed) = run_hs(src, Duration::from_secs(5));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout, "True\nFalse\n\"<<timeout>>\"\nTrue\nTrue\n");
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
}
