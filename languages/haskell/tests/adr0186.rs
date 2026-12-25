//! ADR 0186: a `newtype` value is the value of its field.

mod ghc_programs;

use mimoid::{
    CompileOptions, DEFAULT_RUN_STACK_BYTES, EmitKind, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_hs::program::{
    HaskellCompileOptions, compile_program, compile_program_with_exports,
    compile_program_with_options,
};
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe_with_options};
use mimoid_lang_common::harness::run_wasm_in_worker;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn check(prefix: &str) {
    ghc_programs::check(include_str!("adr0186/programs.txt"), prefix);
}

#[test]
fn adr0186_i1_seq_forces_the_field() {
    check("i1 ");
}

/// Other declarations have no field, or more than one, to be the value.
#[test]
fn adr0186_i1_a_newtype_has_one_constructor_with_one_field() {
    ghc_programs::check(include_str!("adr0186/newtypes.txt"), "");
}

#[test]
fn adr0186_i2_newtype_patterns_do_not_force() {
    check("i2 ");
}

#[test]
fn adr0186_i3_coerce_round_trips() {
    check("i3 ");
}

#[test]
fn adr0186_i4_records_shows_and_monads_are_unchanged() {
    check("i4 ");
}

#[test]
fn adr0186_i1_the_interface_tells_newtypes() {
    let src = "module M where\nnewtype N = N { unN :: Int }\ndata D = D Int\ndata E\n";
    let out = compile_program_with_options(
        &[SourceText::utf8("M.hs", src)],
        &HaskellCompileOptions::default(),
    )
    .unwrap();
    let mut types: Vec<(&str, bool)> = out
        .interface
        .data_types
        .iter()
        .map(|d| (d.name.as_str(), d.is_newtype))
        .collect();
    types.sort_unstable();
    assert_eq!(types, [("D", false), ("E", false), ("N", true)]);
}

/// A fold of a value with 100,000 nested newtypes. Wasm needs the large stack of ADR 0182.
const DEEP: &str = r#"newtype Fix f = Fix (f (Fix f))
data L a r = Nil | Cons a r
instance Functor (L a) where
  fmap _ Nil = Nil
  fmap f (Cons a r) = Cons a (f r)
cata :: Functor f => (f a -> a) -> Fix f -> a
cata g (Fix x) = g (fmap (cata g) x)
build :: Int -> Fix (L Int)
build n = go n (Fix Nil) where { go 0 acc = acc; go k acc = go (k - 1) (Fix (Cons k acc)) }
main :: IO ()
main = print (cata (\l -> case l of { Nil -> 0; Cons a r -> a + r }) (build 100000))
"#;

#[test]
fn adr0186_i1_deep_nested_newtypes_fold() {
    let mods = compile_program(&[SourceText::utf8("A.hs", DEEP)]).unwrap();
    let core = link_frontend_modules(&mods).expect("link");
    let options = CompileOptions {
        optimize: true,
        target: TargetTriple::Wasm32UnknownUnknown,
        ..CompileOptions::default()
    };
    let wasm = compile_frontend_core(&core, &options).expect("compile to wasm");
    let out = run_wasm_in_worker(&wasm.artifact, &[]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "5000050000\n",
        "{out:?}"
    );

    let Some(target) = host_target() else {
        return;
    };
    let dir = temp_dir("deep");
    let options = CompileOptions {
        target,
        run_stack_bytes: DEFAULT_RUN_STACK_BYTES,
        ..options
    };
    compile_to_host_native_exe_with_options(&core, &options, &dir.join("deep")).expect("link");
    let out = Command::new(dir.join("deep")).output().expect("run");
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "5000050000\n",
        "{out:?}"
    );
}

/// Values of nested newtypes, `ST` with local recursion, and closures that refer to each other.
const HEAP: &str = r#"module Main (run) where
import Control.Monad.ST
import Data.STRef

newtype Fix f = Fix (f (Fix f))
data L r = Nil | Cons Int r
newtype State s a = State (s -> (a, s))
newtype Box a = Box { unBox :: a }

runS :: State s a -> s -> (a, s)
runS (State f) = f

count :: Int -> State Int Int
count n = go n
  where
    go 0 = State (\s -> (s, s))
    go k = State (\s -> runS (if even k then go (k - 1) else back k) (s + k))
    back k = State (\s -> runS (go (k - 1)) (s * 2 - s))

total :: Int -> Int
total n = runST (do
  r <- newSTRef (0 :: Int)
  let loop 0 = readSTRef r
      loop k = modifySTRef r (+ k) >> loop (k - 1)
  loop n)

build :: Int -> Fix L
build n = go n (Fix Nil) where { go 0 acc = acc; go k acc = go (k - 1) (Fix (Cons k acc)) }

size :: Fix L -> Int
size (Fix Nil) = 0
size (Fix (Cons _ r)) = 1 + size r

run :: Int -> [Box Int]
run n = [Box (fst (runS (count n) 0)), Box (total n), Box (size (build (n * 100))), Box (unBox (Box n))]
"#;

/// Drops each result. The first call evaluates top-level values, which stay (ADR 0220).
const HEAP_DRIVER: &str = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_drop(int64_t);
extern int64_t run(int64_t);
int main(void) {
    long long kept = 0;
    for (int i = 0; i < 20; i++) {
        __mimoid_drop(run(((int64_t)(i % 5 + 5) << 1) | 1));
        long long used = (long long)__mimoid_heap_in_use();
        if (i == 0) kept = used;
        if (used != kept) {
            printf("call %d left %lld bytes, not %lld\n", i, used, kept);
            return 1;
        }
    }
    puts("ok");
    return 0;
}
"#;

fn host_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mimoid-adr0186-{tag}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn adr0186_i5_dropping_nested_newtypes_leaves_no_heap() {
    let Some(target) = host_target() else {
        return;
    };
    let src = SourceText::utf8("Main.hs", HEAP);
    let mods = compile_program_with_exports(&[src], &["run".to_owned()]).expect("compile Haskell");
    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        run_stack_bytes: DEFAULT_RUN_STACK_BYTES,
        ..CompileOptions::for_embedding()
    };
    let lib = compile_frontend_core(&mods[0], &opts).expect("compile library");
    let dir = temp_dir("heap");
    fs::write(dir.join("libprog.a"), &lib.artifact).unwrap();
    fs::write(dir.join("driver.c"), HEAP_DRIVER).unwrap();
    let cc = Command::new("cc")
        .current_dir(&dir)
        .args(["-pthread", "driver.c", "libprog.a", "-o", "driver"])
        .output()
        .expect("invoke cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let out = Command::new(dir.join("driver")).output().unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ok\n");
}
