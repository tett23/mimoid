//! ADR 0220: a Haskell value at the top level is evaluated at most once.
//!
//! The expected results are those of GHC 9.14.1, except for exceptions and cycles.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use mimoid_hs::program::{compile_program, compile_program_with_exports};
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe_with_options};
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_without_and_with_optimization,
};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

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

fn temp_dir() -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("mimoid_adr0220_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// `body` in a module `Main` with the imports that the tests need.
fn main_module(body: &str) -> String {
    format!(
        "module Main where\n\
         import Control.Exception\n\
         import Data.IORef\n\
         import System.IO.Unsafe (unsafePerformIO)\n\n\
         traced :: String -> a -> a\n\
         traced s x = unsafePerformIO (putStr s >> return x)\n\n{body}"
    )
}

fn compile(files: &[(&str, &str)]) -> FrontendCoreModule {
    let files: Vec<SourceText> = files
        .iter()
        .map(|(path, src)| SourceText::utf8(*path, *src))
        .collect();
    let mods = compile_program(&files).expect("compile Haskell");
    link_frontend_modules(&mods).expect("link")
}

fn compile_main(body: &str) -> FrontendCoreModule {
    compile(&[("Main.hs", &main_module(body))])
}

/// The names in the messages about cycles, one for each value that is evaluated once.
fn values(module: &FrontendCoreModule) -> Vec<&str> {
    module
        .cafs
        .iter()
        .map(|caf| {
            let origin = caf.origin.expect("an origin");
            module.origins[origin.0 as usize]
                .cyclic_message
                .strip_prefix("mimoid: ")
                .and_then(|m| m.strip_suffix(" depends on its own value\n"))
                .expect("the form of the message")
        })
        .collect()
}

/// Links `driver` in C with a library that exports `exports`, and runs it.
fn assert_driver(src: &str, exports: &[&str], driver: &str) {
    let Some(target) = host_target() else {
        return;
    };
    let exports: Vec<String> = exports.iter().map(|&e| e.to_owned()).collect();
    let mods = compile_program_with_exports(&[SourceText::utf8("Main.hs", src)], &exports)
        .expect("compile Haskell");
    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::for_embedding()
    };
    let lib = compile_frontend_core(&mods[0], &opts).expect("compile library");
    let dir = temp_dir();
    fs::write(dir.join("libprog.a"), &lib.artifact).expect("write library");
    let driver = format!(
        "#include <stdint.h>\n#include <stdio.h>\n\
         extern int64_t __mimoid_heap_in_use(void);\n\
         extern void __mimoid_reset_heap(void);\n\
         extern void __mimoid_drop(int64_t);\n\
         #define INT(n) (((int64_t)(n) << 1) | 1)\n\
         #define CHECK(got, want) do {{ long long g = (long long)(got), w = (want); \\\n\
         if (g != w) {{ printf(\"line %d: %lld, not %lld\\n\", __LINE__, g, w); return 1; }} \\\n\
         }} while (0)\n{driver}"
    );
    fs::write(dir.join("driver.c"), driver).expect("write driver");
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
    let out = Command::new(dir.join("driver")).output().expect("run");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{:?}: {}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Runs `cmd`, which has to stop within 10 seconds.
fn run_within_limit(cmd: &mut Command) -> Output {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run");
    let start = Instant::now();
    while child.try_wait().expect("wait").is_none() {
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("still running after 10 seconds");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("output")
}

const REFS: &str = "\
r :: IORef Int
r = unsafePerformIO (newIORef 0)

s :: IORef Int
s = unsafePerformIO (newIORef 0)
";

const REFS_MAIN: &str = "
main :: IO ()
main = do
  readIORef r >>= print
  modifyIORef r (+ 1)
  readIORef r >>= print
  modifyIORef r (+ 1)
  readIORef r >>= print
  readIORef s >>= print
";

#[test]
fn adr0220_i1_i3_top_level_refs_are_shared() {
    let pragmas = "{-# NOINLINE r #-}\n{-# NOINLINE s #-}\n";
    let refs = format!(
        "module Refs where\nimport Data.IORef\nimport System.IO.Unsafe (unsafePerformIO)\n\n{REFS}"
    );
    let main = format!("module Main where\nimport Data.IORef\nimport Refs\n{REFS_MAIN}");
    for program in [
        compile_main(&format!("{REFS}{REFS_MAIN}")),
        compile_main(&format!("{pragmas}{REFS}{REFS_MAIN}")),
        compile(&[("Main.hs", &main), ("Refs.hs", &refs)]),
    ] {
        assert_e2e_without_and_with_optimization(&[program], "0\n1\n2\n0\n");
    }
}

#[test]
fn adr0220_i1_i2_values_are_evaluated_at_most_once() {
    let program = compile_main(
        r#"
once :: Int
once = traced "O" 5

many :: Int
many = traced "M" 5

unused :: Int
unused = traced "U" 5

a, b :: Int
(a, b) = traced "P" (1, 2)

second, first :: Int
(second, Just first) = traced "Q" (2, Just 1)

xs, ys :: [Int]
xs = traced "X" (1 : ys)
ys = traced "Y" (2 : xs)

class Value a where
  value :: a

instance Value Int where
  value = traced "V" 7

viaDict :: Value a => a -> a
viaDict _ = value

boxed :: Maybe Int
boxed = Just (traced "B" 3)

unbox :: Maybe Int -> Int
unbox = maybe 0 id

loop :: Int -> Int -> Int
loop 0 acc = acc
loop n acc = loop (n - 1) (acc + many)

say :: Show a => a -> IO ()
say x = putStrLn (' ' : show x)

main :: IO ()
main = do
  say once
  say (loop 1000 0)
  say (a + b + a)
  say (first + second)
  say (take 5 xs)
  say ((value :: Int) + value + viaDict 0)
  say (unbox boxed + unbox boxed)
"#,
    );
    let want = "O 5\nM 5000\nP 4\nQ 3\nXY [1,2,1,2,1]\nV 21\nB 6\n";
    assert_e2e_without_and_with_optimization(&[program], want);
}

#[test]
fn adr0220_i1_default_methods_are_evaluated_once_per_instance() {
    let program = compile_main(
        r#"
newtype Tag a = Tag Int

untag :: Tag a -> Int
untag (Tag n) = n

class Tagged a where
  tag :: Tag a
  tag = traced "D" (Tag 5)
  untagged :: a -> Int
  untagged _ = 1

instance Tagged Int
instance Tagged Bool where
  untagged _ = 2
instance Tagged a => Tagged [a]

int :: Tag Int -> Int
int = untag

viaDict :: Tagged a => a -> Int
viaDict x = untag (tagOf x) + untagged x

tagOf :: Tagged a => a -> Tag a
tagOf _ = tag

main :: IO ()
main = do
  print (int tag + int tag + int tag + viaDict (0 :: Int) + viaDict (1 :: Int))
  print (viaDict True + untag (tag :: Tag Bool))
  print (viaDict [True])
"#,
    );
    assert_e2e_without_and_with_optimization(&[program], "D27\nD12\nD6\n");
}

#[test]
fn adr0220_i1_i3_exported_values_are_shared_with_haskell() {
    let src = main_module(
        "r :: IORef Int\nr = unsafePerformIO (newIORef 0)\n\n\
         counted :: Int\ncounted = unsafePerformIO (modifyIORef r (+ 1) >> readIORef r)\n\n\
         plus :: Int -> Int\nplus n = counted + n\n\n\
         add :: Int -> Int\nadd n = unsafePerformIO (modifyIORef r (+ n) >> readIORef r)\n",
    );
    assert_driver(
        &src,
        &["counted", "plus", "add"],
        "extern int64_t counted(void);\nextern int64_t plus(int64_t);\nextern int64_t add(int64_t);\n\
         int main(void) {\n\
         CHECK(counted(), INT(1));\n\
         CHECK(counted(), INT(1));\n\
         CHECK(plus(INT(10)), INT(11));\n\
         CHECK(add(INT(5)), INT(6));\n\
         CHECK(add(INT(5)), INT(11));\n\
         __mimoid_reset_heap();\n\
         CHECK(add(INT(0)), INT(0));\n\
         return 0;\n}\n",
    );
}

#[test]
fn adr0220_i4_failed_values_are_evaluated_again() {
    let program = compile_main(
        r#"
bad :: Int
bad = unsafePerformIO (putStr "E" >> throwIO (ErrorCall "bad"))

attempt :: IO ()
attempt = catch (evaluate bad >>= print) (\e -> putStrLn (case e of ErrorCall m -> m))

main :: IO ()
main = attempt >> attempt
"#,
    );
    assert_e2e_wasm_and_native(&[program], "Ebad\nEbad\n");
}

/// Values that need themselves, and the name in the message.
const CYCLES: &[(&str, &str)] = &[
    ("x :: Int\nx = x + 1\n", "Main.x"),
    ("x, y :: Int\nx = y\ny = x\n", "Main.x"),
    ("x, y :: Int\n(x, y) = (y, x)\n", ""),
];

#[test]
fn adr0220_i5_cycles_stop() {
    let Some(target) = host_target() else {
        return;
    };
    for (decls, _) in CYCLES {
        let program = compile_main(&format!("{decls}\nmain :: IO ()\nmain = print x\n"));
        let opts = CompileOptions {
            target,
            ..CompileOptions::default()
        };
        let dir = temp_dir();
        let exe = dir.join("prog");
        compile_to_host_native_exe_with_options(&program, &opts, &exe).expect("compile native");
        let out = run_within_limit(&mut Command::new(&exe));
        let _ = fs::remove_dir_all(&dir);
        assert!(!out.status.success(), "{decls}: {out:?}");
    }
    let program =
        compile_main("xs :: [Int]\nxs = 1 : xs\n\nmain :: IO ()\nmain = print (take 3 xs)\n");
    assert_e2e_wasm_and_native(&[program], "[1,1,1]\n");
}

/// Calls `mimoid_entry`, because the `_start` of a Haskell program does not run its `main`.
const WASI_RUNNER: &str = "\
import fs from 'node:fs';
const wasm = await WebAssembly.compile(fs.readFileSync(process.argv[2]));
let memory;
// The program stops before it writes, so its other imports are never called.
const imports = { wasi_snapshot_preview1: {
  proc_exit: (code) => process.exit(code),
  fd_write: (fd, iovs, count, written) => {
    const view = new DataView(memory.buffer);
    let size = 0;
    for (let i = 0; i < count; i++) {
      const [at, length] = [0, 4].map((o) => view.getUint32(iovs + 8 * i + o, true));
      size += fs.writeSync(fd, new Uint8Array(memory.buffer, at, length));
    }
    view.setUint32(written, size, true);
    return 0;
  },
} };
for (const { module, name } of WebAssembly.Module.imports(wasm)) {
  (imports[module] ??= {})[name] ??= () => 0n;
}
const { exports } = await WebAssembly.instantiate(wasm, imports);
memory = exports.memory;
exports.mimoid_entry();
";

#[test]
fn adr0220_i5_wasm_cycles_name_the_binding() {
    for (decls, name) in CYCLES {
        let program = compile_main(&format!("{decls}\nmain :: IO ()\nmain = print x\n"));
        let opts = CompileOptions {
            target: TargetTriple::Wasm32Wasip1,
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        };
        let wasm = compile_frontend_core(&program, &opts).expect("compile wasm");
        let dir = temp_dir();
        fs::write(dir.join("prog.wasm"), &wasm.artifact).expect("write wasm");
        fs::write(dir.join("run.mjs"), WASI_RUNNER).expect("write runner");
        let mut node = Command::new("node");
        node.arg(dir.join("run.mjs")).arg(dir.join("prog.wasm"));
        let out = run_within_limit(&mut node);
        let _ = fs::remove_dir_all(&dir);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(70), "{decls}: {stderr}");
        if !name.is_empty() {
            let message = format!("mimoid: {name} depends on its own value\n");
            assert!(stderr.contains(&message), "{decls}: {stderr}");
        }
    }
}

#[test]
fn adr0220_i6_heap_does_not_grow_on_the_second_call() {
    assert_driver(
        "module Main (table, look) where\n\n\
         table :: [Int]\ntable = map (* 2) [1 .. 100]\n\n\
         look :: Int -> [Int]\nlook n = map (+ n) (take n table)\n",
        &["table", "look"],
        "extern int64_t table(void);\nextern int64_t look(int64_t);\n\
         int main(void) {\n\
         long long before = 0;\n\
         for (int i = 0; i < 5; i++) {\n\
         __mimoid_drop(look(INT(50)));\n\
         __mimoid_drop(table());\n\
         long long used = (long long)__mimoid_heap_in_use();\n\
         if (i > 0) CHECK(used, before);\n\
         before = used;\n\
         }\n\
         __mimoid_reset_heap();\n\
         CHECK(__mimoid_heap_in_use(), 0);\n\
         return 0;\n}\n",
    );
}

#[test]
fn adr0220_i7_values_without_work_are_not_cells() {
    let program = compile(&[(
        "Main.hs",
        r#"{-# LANGUAGE MagicHash #-}
module Main where
import GHC.Exts

int, applied :: Int
int = 3
applied = succ int

char :: Char
char = 'a'

double :: Double
double = 1.5

empty :: String
empty = ""

lambda :: Int -> Int
lambda = \x -> x

unlifted :: Int#
unlifted = 3# +# 4#

constrained :: Num a => a
constrained = 1 + 2

function :: Int -> Int
function n = n

main :: IO ()
main = do
  print (I# unlifted + lambda int + function constrained + applied)
  print (char, double, empty)
"#,
    )]);
    let values: Vec<&str> = values(&program)
        .into_iter()
        .filter(|name| name.starts_with("Main."))
        .collect();
    assert!(values.contains(&"Main.applied"), "{values:?}");
    for name in [
        "int",
        "char",
        "double",
        "empty",
        "lambda",
        "unlifted",
        "constrained",
        "function",
    ] {
        assert!(
            !values.contains(&format!("Main.{name}").as_str()),
            "{name}: {values:?}"
        );
    }
    assert_e2e_wasm_and_native(&[program], "17\n('a',1.5,\"\")\n");
}

#[test]
fn adr0220_i1_i7_string_constants_are_cells() {
    let program = compile_main(
        "text :: String\ntext = \"abc\"\n\n\
         main :: IO ()\nmain = putStrLn (text ++ text)\n",
    );
    let count = |name: &str| values(&program).iter().filter(|v| **v == name).count();
    assert_eq!(count("Main.text"), 1);
    assert_e2e_wasm_and_native(&[program], "abcabc\n");
}

#[test]
fn adr0220_i5_names_of_methods_and_dictionaries() {
    let program = compile_main(
        "class Named a where\n  name :: [a]\n\n\
         data T = T deriving Show\n\n\
         instance Named T where\n  name = [T, T]\n\n\
         viaDict :: Named a => a -> [a]\nviaDict _ = name\n\n\
         main :: IO ()\nmain = print (viaDict T)\n",
    );
    let values = values(&program);
    assert!(values.contains(&"Main.Named.name"), "{values:?}");
    assert!(values.contains(&"Main.Named T"), "{values:?}");
    assert_e2e_wasm_and_native(&[program], "[T,T]\n");
}

#[test]
fn adr0220_i7_exported_pointfree_functions_keep_working() {
    let src = "module Main (f) where\n\n\
               g :: Int -> Int\ng n = n + 1\n\nh :: Int -> Int\nh n = n * 2\n\n\
               f :: Int -> Int\nf = g . h\n";
    let mods = compile_program_with_exports(&[SourceText::utf8("Main.hs", src)], &["f".to_owned()])
        .expect("compile Haskell");
    assert_eq!(values(&mods[0]), ["Main.f"]);
    assert_driver(
        src,
        &["f"],
        "extern int64_t f(int64_t);\n\
         int main(void) {\n\
         CHECK(f(INT(5)), INT(11));\n\
         CHECK(f(INT(6)), INT(13));\n\
         return 0;\n}\n",
    );
}
