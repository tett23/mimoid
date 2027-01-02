//! ADR 0334: Idris 2 `IO` actions are values that run each time they are executed.
//!
//! Expected outputs are taken from Idris 2 0.8.0 (Chez Scheme).

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{CompileOptions, EmitKind, HostDispatchMode, compile_frontend_core};
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::{compile_program, host_target};
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_without_and_with_optimization,
};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

fn assert_prints_both_opts(src: &str, expected: &str) {
    assert_e2e_without_and_with_optimization(&compile(src), expected);
}

#[test]
fn adr0334_i1_i2_i3_i4_actions_run_on_each_execution_and_in_order() {
    assert_prints_both_opts(
        r#"module Main

import Data.IORef
import PrimIO

unused : IO () -> IO ()
unused _ = putStrLn "body"

times : Int -> IO () -> IO ()
times n act = if n <= 0 then pure () else do act; times (n - 1) act

choose : Bool -> IO () -> IO () -> IO ()
choose True t _ = t
choose False _ f = f

revPair : IO () -> (IO (), IO ()) -> IO ()
revPair _ (p, q) = do q; p

record Box where
  constructor MkBox
  run : IO ()

runAll : List (IO ()) -> IO ()
runAll [] = pure ()
runAll (x :: xs) = do x; runAll xs

runRev : List (IO ()) -> IO ()
runRev [] = pure ()
runRev (x :: xs) = do runRev xs; x

topAct : IO ()
topAct = putStrLn "top"

lazyAct : Lazy (IO ()) -> IO ()
lazyAct act = do act; act

polyMonad : Monad m => m () -> m ()
polyMonad a = do a; a

polyHasIO : HasIO io => io () -> io ()
polyHasIO a = do a; a

myPrim : IORef Int -> PrimIO Int
myPrim r w =
  let x = unsafePerformIO (do modifyIORef r (+ 1); readIORef r)
   in MkIORes x w

main : IO ()
main = do
  putStrLn "--I1/I2--"
  times 0 (putStrLn "z")
  times 1 (putStrLn "o")
  times 3 (putStrLn "x")
  unused (putStrLn "skip")
  let skipLet : IO () = putStrLn "skip2"
  choose True (putStrLn "t") (putStrLn "f")
  let a = putStrLn "la"
  putStrLn "b"
  a
  a
  r <- newIORef 0
  let g = do modifyIORef r (+ 1); readIORef r
  v1 <- g
  v2 <- g
  printLn (v1, v2)
  inner <- pure (putStrLn "in")
  putStrLn "2"
  inner
  _ <- pure (the (IO ()) (putStrLn "never"))
  putStrLn "--I3--"
  revPair (putStrLn "u") (putStrLn "p", putStrLn "q")
  let mapped = map putStrLn ["1", "2"]
  putStrLn "b"
  runRev mapped
  putStrLn "--I4--"
  let bx = MkBox (putStrLn "rec")
  putStrLn "b"
  bx.run
  bx.run
  let l0 : List (IO ()) = []
  let l1 = [putStrLn "s1"]
  let l2 = [putStrLn "m1", putStrLn "m2"]
  putStrLn "bl"
  runAll l0; runAll l0
  runAll l1; runAll l1
  runAll l2; runAll l2
  lazyAct (putStrLn "lz")
  polyMonad (putStrLn "pm")
  polyHasIO (putStrLn "hi")
  let t = topAct
  putStrLn "bt"
  t
  t
  pr <- newIORef 10
  let pa = fromPrim (myPrim pr)
  let pb = primIO (myPrim pr)
  p1 <- pa
  p2 <- pb
  printLn (p1, p2)
"#,
        "\
--I1/I2--
o
x
x
x
body
t
b
la
la
(1, 2)
2
in
--I3--
q
p
b
2
1
--I4--
b
rec
rec
bl
s1
s1
m1
m2
m1
m2
lz
lz
pm
pm
hi
hi
bt
top
top
(11, 12)
",
    );
}

#[test]
fn adr0334_i4_functor_applicative_monad_and_io_either() {
    assert_prints_both_opts(
        r#"module Main

import Data.IORef

data IOEither a b = MkIOEither (IO (Either a b))

Functor (IOEither a) where
  map func (MkIOEither x) = MkIOEither (map (map func) x)

liftA2 : Applicative f => (a -> b -> c) -> f a -> f b -> f c
liftA2 f a b = (map f a) <*> b

Applicative (IOEither a) where
  pure x = MkIOEither (pure (pure x))
  (<*>) (MkIOEither x) (MkIOEither y) = MkIOEither (liftA2 (<*>) x y)

Monad (IOEither a) where
  (>>=) (MkIOEither x) f = MkIOEither (do x' <- x
                                          (case x' of
                                                (Left l) => pure (Left l)
                                                (Right r) => let MkIOEither g = f r in
                                                                 g))
  join x = x >>= id

runIOEither : IOEither a b -> IO (Either a b)
runIOEither (MkIOEither x) = x

stepIO : IORef Int -> IO Int
stepIO r = do
  modifyIORef r (+ 1)
  readIORef r

applyF : Functor f => f Int -> f Int
applyF = map (+ 10)

applyA : Applicative f => f (Int -> Int) -> f Int -> f Int
applyA f x = f <*> x

applyM : Monad m => m Int -> (Int -> m Int) -> m Int
applyM a k = a >>= k

main : IO ()
main = do
  r <- newIORef 0
  let g = readIORef r
  a0 <- g
  writeIORef r 1
  a1 <- g
  writeIORef r 2
  a2 <- g
  printLn (a0, a1, a2)

  x1 <- applyF (do putStrLn "f1"; pure 5)
  printLn x1
  x2 <- applyA (do putStrLn "af"; pure (* 2)) (do putStrLn "ax"; pure 7)
  printLn x2
  x3 <- applyM (do putStrLn "m1"; pure 3) (\v => do putStrLn "m2"; pure (v + 4))
  printLn x3

  r2 <- newIORef 0
  let ioe : IOEither String Int
      ioe = MkIOEither (map (\n => Right (+ n)) (stepIO r2)) <*> MkIOEither (map Right (stepIO r2))
  putStrLn "before-ioe"
  res1 <- runIOEither (the (IOEither String Int) (liftA2 (+) (MkIOEither (map Right (stepIO r2))) (MkIOEither (map Right (stepIO r2)))))
  res2 <- runIOEither (the (IOEither String Int) (do a <- MkIOEither (map Right (stepIO r2))
                                                     b <- MkIOEither (map Right (stepIO r2))
                                                     pure (a * 10 + b)))
  res3 <- runIOEither ioe
  printLn (res1, res2, res3)

  putStrLn "1" >>= \_ => putStrLn "2"
  r3 <- (putStrLn "rep" $> 99)
  r4 <- (88 <$ putStrLn "rep2")
  y <- ((+ 1) <$> (do putStrLn "fmap"; pure 40))
  printLn (r3, r4, y)
"#,
        "\
(0, (1, 2))
f1
15
af
ax
14
m1
m2
7
before-ioe
(Right 3, (Right 34, Right 11))
1
2
rep
rep2
fmap
(99, (88, 41))
",
    );
}

#[test]
fn adr0334_i1_i3_i4_local_fns_without_type_claim_and_let_if_case_order() {
    assert_prints_both_opts(
        r#"module Main

import Data.IORef

cond : IORef Int -> Bool -> IO Bool
cond r b = do
  modifyIORef r (+ 1)
  pure b

evalFlag : IORef Int -> Bool -> Bool
evalFlag r b = unsafePerformIO (cond r b)

main : IO ()
main = do
  r <- newIORef 0
  let chosen = if evalFlag r True then putStrLn "T" else putStrLn "F"
  n1 <- readIORef r
  printLn n1
  chosen
  let c2 = case evalFlag r False of
             True => putStrLn "CT"
             False => putStrLn "CF"
  n2 <- readIORef r
  printLn n2
  c2
  let localInferred x = putStrLn x
  localInferred "li"
  let localInferredVal = localInferred "liv"
  putStrLn "before-liv"
  localInferredVal
  localInferredVal
  let f = putStrLn $ "dollar"
  putStrLn "before-dollar"
  f
  whereNoSig "wn"
  let wnVal = whereNoSig "wnv"
  putStrLn "before-wnv"
  wnVal
  wnVal
  where
    whereNoSig x = putStrLn x
"#,
        "\
1
T
2
CF
li
before-liv
liv
liv
before-dollar
dollar
wn
before-wnv
wnv
wnv
",
    );
}

#[test]
fn adr0334_i5_ten_million_tail_loops() {
    // Both a direct self-recursive IO loop and a loop invoking an IO action passed as argument
    // must run 10,000,000 iterations in constant stack on both native and Wasm.
    let src = r#"module Main

import Data.IORef

directLoop : IORef Int -> Int -> IO Int
directLoop r 0 = readIORef r
directLoop r n = do
  v <- readIORef r
  writeIORef r (v + 1)
  directLoop r (n - 1)

actLoop : IO () -> Int -> IO ()
actLoop act 0 = pure ()
actLoop act n = do
  act
  actLoop act (n - 1)

main : IO ()
main = do
  r1 <- newIORef 0
  res <- directLoop r1 10000000
  printLn res
  r2 <- newIORef 0
  actLoop (modifyIORef r2 (+ 1)) 10000000
  res2 <- readIORef r2
  printLn res2
"#;
    assert_e2e_wasm_and_native(&compile(src), "10000000\n10000000\n");
}

#[test]
fn adr0334_i6_exported_io_function_runs_from_c_each_time() {
    let src = r#"module Main

export
step : Int -> IO Int
step n = do
  printLn (n * 10)
  pure (n + 1)
"#;
    let mods = compile(src);
    let module = mimoid::link_frontend_modules(&mods).expect("link");
    let step_fn = module
        .funcs
        .iter()
        .find(|f| f.name == "Main__step")
        .expect("Main__step exported");
    assert!(step_fn.is_pub, "Main__step should be public");
    assert_eq!(step_fn.params.len(), 1, "Main__step takes 1 parameter");

    let out = compile_frontend_core(
        &module,
        &CompileOptions {
            target: host_target(),
            emit: EmitKind::StaticLib,
            host_dispatch: HostDispatchMode::ContextTable,
            exit_on_runtime_failure: false,
            ..CompileOptions::default()
        },
    )
    .expect("compile staticlib");

    let dir = std::env::temp_dir().join(format!(
        "mimoid_idris2_adr0334_i6_{}_{}",
        std::process::id(),
        TEST_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let lib_a = dir.join("libstep.a");
    let c_file = dir.join("driver.c");
    let exe_file = dir.join("driver");
    std::fs::write(&lib_a, &out.artifact).expect("write libstep.a");
    let c_src = r#"#include <stdint.h>
#include <stdio.h>

extern void __mimoid_set_host_ctx(void *user_data, void *dispatch_fn);
extern int64_t Main__step(int64_t n);

static int64_t host_dispatch(void *ctx, int64_t op_id, const int64_t *argv, int64_t argc, int64_t *out_cost, int64_t *out_err) {
    (void)ctx;
    *out_cost = 0;
    *out_err = 0;
    if (op_id == 0 && argc >= 1 && argv[0] != 0) {
        const uint8_t *p = (const uint8_t *)(uintptr_t)argv[0];
        uint32_t len = *(const uint32_t *)(p + 8);
        fwrite(p + 16, 1, len, stdout);
        fflush(stdout);
    }
    return 0;
}

int main(void) {
    __mimoid_set_host_ctx(NULL, (void *)host_dispatch);
    int64_t a = Main__step((3 << 1) | 1);
    int64_t b = Main__step((7 << 1) | 1);
    printf("ret=%lld,%lld\n", (long long)(a >> 1), (long long)(b >> 1));
    return 0;
}
"#;
    std::fs::write(&c_file, c_src).expect("write driver.c");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let st = Command::new(&cc)
        .args([
            "-O2",
            c_file.to_str().unwrap(),
            lib_a.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .status()
        .expect("run cc");
    assert!(st.success(), "cc failed");
    let run = Command::new(&exe_file).output().expect("run driver");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run.status.success(),
        "driver failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), "30\n70\nret=4,8\n");
}
