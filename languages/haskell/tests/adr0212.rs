//! ADR 0212: `System.FilePath` and `System.Directory` follow GHC.
//!
//! The expected results are those of GHC 9.10.3 with filepath 1.5.4.0 and directory 1.3.8.5.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, RtHostEffects, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn assert_matches_ghc(name: &str, src: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)])
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

/// `System.FilePath` has the rules of POSIX for every target.
#[test]
fn adr0212_i1_filepath_matches_ghc() {
    assert_matches_ghc(
        "System.FilePath",
        include_str!("fixtures/adr0212/filepath.hs"),
        include_str!("fixtures/adr0212/posix.txt"),
    );
}

#[test]
fn adr0212_i1_windows_filepath_matches_ghc() {
    let src = include_str!("fixtures/adr0212/filepath.hs").replacen(
        "import System.FilePath\n",
        "import System.FilePath.Windows\n",
        1,
    );
    assert_matches_ghc(
        "System.FilePath.Windows",
        &src,
        include_str!("fixtures/adr0212/windows.txt"),
    );
}

/// A name from `System.FilePath` and the same name from `System.FilePath.Posix` are one.
#[test]
fn adr0212_i1_filepath_exports_the_posix_module() {
    assert_matches_ghc(
        "both modules",
        r#"import System.FilePath
import System.FilePath.Posix
import qualified System.FilePath.Windows as W
main :: IO ()
main = do
  print ("a" </> "b" <.> "c", makeRelative "/a" "/a/b", takeDirectory "//a")
  print ("a" W.</> "b" W.<.> "c", W.takeDirectory "C:\\a\\b", W.pathSeparator)
"#,
        "(\"a/b.c\",\"b\",\"//\")\n(\"a\\\\b.c\",\"C:\\\\a\",'\\\\')\n",
    );
}

/// A directory of its own, which ends with the value.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("mimoid_hs_adr0212_{}_{seq}", std::process::id()));
        fs::create_dir_all(dir.join("work")).expect("temp dir");
        Self(dir)
    }

    fn work(&self) -> PathBuf {
        self.0.join("work")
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

fn compile(src: &str) -> FrontendCoreModule {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile Haskell");
    link_frontend_modules(&mods).expect("link")
}

/// Runs the program in the empty directory `work` of `dir`, with only the variables of `env`.
fn run(src: &str, dir: &Dir, env: &[(&str, &str)]) -> Output {
    let exe = dir.0.join("main");
    compile_to_host_native_exe(&compile(src), native_target(), true, &exe).expect("link");
    Command::new("/bin/sh")
        .args(["-c", "umask 022; exec \"$0\""])
        .arg(&exe)
        .current_dir(dir.work())
        .env_clear()
        .envs(env.iter().copied())
        .output()
        .expect("run")
}

fn assert_prints(out: &Output, expected: &str) {
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    let stdout = String::from_utf8_lossy(&out.stdout);
    for (i, (a, b)) in stdout.lines().zip(expected.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(stdout, expected);
    assert!(out.status.success(), "{out:?}");
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o7777
}

/// The state of the files, the failures (I3), the questions that do not throw (I4), the links that
/// a removal does not follow (I5), the modes (I7) and the failed copies (I8).
#[test]
fn adr0212_i2_directory_operations_match_ghc() {
    let dir = Dir::new();
    if fs::metadata(dir.work()).expect("metadata").uid() == 0 {
        println!("skipped: the permissions of files do not stop root");
        return;
    }
    let env = [("HOME", "/h"), ("TMPDIR", "/x"), ("PATH", "d::d/nope")];
    let out = run(include_str!("fixtures/adr0212/directory.hs"), &dir, &env);
    assert_prints(&out, include_str!("fixtures/adr0212/directory.txt"));
    assert_eq!(mode(&dir.work().join("d")), 0o755);
    assert_eq!(mode(&dir.work().join("posix")), 0o700);
}

#[test]
fn adr0212_i2_missing_variables_have_the_defaults_of_ghc() {
    let src = include_str!("fixtures/adr0212/environment.hs");
    let out = run(src, &Dir::new(), &[]);
    let expected = include_str!("fixtures/adr0212/environment.txt");
    assert_prints(&out, expected);
    // The ADR gives an empty variable the same meaning. GHC returns the empty string.
    let homes = "import System.Directory\nmain :: IO ()\n\
                 main = do\n  getTemporaryDirectory >>= putStrLn\n  \
                 fmap (take 1) getHomeDirectory >>= putStrLn\n";
    let out = run(homes, &Dir::new(), &[("HOME", ""), ("TMPDIR", "")]);
    assert_prints(&out, "/tmp\n/\n");
}

/// macOS does not take a name that is not UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn adr0212_i6_names_that_are_not_utf8_round_trip() {
    let dir = Dir::new();
    let name = std::ffi::OsString::from_vec(vec![0x61, 0xff]);
    fs::write(dir.work().join(name), "found").expect("write");
    let src = "import qualified Data.ByteString as BS\nimport System.Directory\n\
               main :: IO ()\nmain = do\n  names <- listDirectory \".\"\n  \
               print names\n  mapM BS.readFile names >>= print\n";
    assert_prints(&run(src, &dir, &[]), "[\"a\\56575\"]\n[\"found\"]\n");
}

#[test]
fn adr0212_i9_unused_host_effects_are_absent() {
    let names = |src: &str| -> Vec<String> {
        let mut ops: Vec<_> = compile(src)
            .host_effects
            .into_iter()
            .map(|e| e.op)
            .collect();
        ops.retain(|op| op != "rt_hput_bytes" && op != "rt_putstr");
        ops
    };
    let none: [&str; 0] = [];
    assert_eq!(names("main :: IO ()\nmain = putStrLn \"a\"\n"), none);
    let list = "import System.Directory\nmain :: IO ()\nmain = listDirectory \".\" >>= print\n";
    assert_eq!(names(list), ["rt_dir_into"]);
}

#[test]
fn adr0212_i10_executables_without_c_name_the_function() {
    for (action, name) in [
        ("doesDirectoryExist \"/\" >>= print", "doesDirectoryExist"),
        ("createDirectory \"a\"", "createDirectory"),
        ("getHomeDirectory >>= putStrLn", "getHomeDirectory"),
    ] {
        let module = compile(&format!(
            "import System.Directory\nmain :: IO ()\nmain = {action}\n"
        ));
        let options = CompileOptions {
            target: native_target(),
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        };
        let error = compile_frontend_core(&module, &options).expect_err("refused");
        let text = error.to_string();
        assert!(
            text.contains(name) || (name == "getHomeDirectory" && text.contains("lookupEnv")),
            "{action}: {text}"
        );
    }
}

#[test]
fn adr0212_i10_wasip1_reports_unsupported() {
    let module = compile(
        "import Control.Exception\nimport Data.List (isInfixOf)\nimport System.Directory\n\
         import System.FilePath\n\n\
         failure :: IO a -> IO ()\n\
         failure act = do\n  r <- try act\n  \
         print (either (\\e -> isInfixOf \"unsupported operation\" (show (e :: IOException))) (const False) r)\n\n\
         main :: IO ()\nmain = do\n  \
         mapM doesDirectoryExist [\"/\", \"a\"] >>= print\n  doesPathExist \"/\" >>= print\n  \
         mapM_ failure [() <$ listDirectory \"/\", createDirectory \"d\", copyFile \"a\" \"b\", removeFile \"a\", () <$ getCurrentDirectory]\n  \
         canonicalizePath \"/a/./b\" >>= putStrLn\n  putStrLn (takeBaseName \"a/b.c\")\n",
    );
    let options = CompileOptions {
        target: TargetTriple::Wasm32Wasip1,
        emit: EmitKind::Exe,
        rt_host_effects: RtHostEffects::Wasi,
        optimize: true,
        ..CompileOptions::default()
    };
    let wasm = compile_frontend_core(&module, &options)
        .expect("compile")
        .artifact;
    let dir = Dir::new();
    let (program, runner) = (dir.0.join("main.wasm"), dir.0.join("run.mjs"));
    fs::write(&program, wasm).expect("write wasm");
    fs::write(
        &runner,
        "import fs from 'node:fs';\n\
         import { WASI } from 'node:wasi';\n\
         const wasi = new WASI({ version: 'preview1', returnOnExit: true });\n\
         const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));\n\
         process.exitCode = wasi.start(new WebAssembly.Instance(module, wasi.getImportObject()));\n",
    )
    .expect("write runner");
    let out = Command::new("node")
        .arg("--no-warnings")
        .arg(&runner)
        .arg(&program)
        .output()
        .expect("run node");
    assert_prints(
        &out,
        "[False,False]\nFalse\nTrue\nTrue\nTrue\nTrue\nTrue\n/a/b\nb\n",
    );
}

/// A program that names nothing of `Read` does not load the instances.
#[test]
fn adr0212_i2_values_can_be_read() {
    let src = "import System.Directory\nimport System.Posix.Types\n\n\
               main :: IO ()\nmain = do\n  \
               let p = setOwnerReadable True emptyPermissions\n  \
               print (read (show p) == p, (read \" ( XdgCache )\" :: XdgDirectory))\n  \
               print (map read (words \"XdgDataDirs XdgConfigDirs\") == [XdgDataDirs, XdgConfigDirs])\n  \
               print (read \"448\" :: FileMode)\n";
    let out = run(src, &Dir::new(), &[]);
    assert_prints(&out, "(True,XdgCache)\nTrue\n448\n");
}

/// A name of the library that needs no `System.Directory`: the modes of files.
#[test]
fn adr0212_i1_file_modes_show_as_numbers() {
    let src = "import Data.Bits\nimport System.Posix.Types\n\nmain :: IO ()\nmain = do\n  \
               let m = 0o700 :: FileMode\n  print m\n  print (m .|. 7, toInteger m, m > 1, CMode 3)\n";
    let out = run(src, &Dir::new(), &[]);
    assert_prints(&out, "448\n(455,448,True,3)\n");
}
