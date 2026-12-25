//! ADR 0215: `Data.Version`, and the `Paths_` modules from the names and versions of packages.
//! The expected outputs are those of GHC 9.10.3 and of a package that cabal built with it.

use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use mimoid_hs::packages::HaskellPackage;
use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::process::Command;

fn options(packages: &[&str]) -> HaskellCompileOptions {
    HaskellCompileOptions {
        packages: packages
            .iter()
            .map(|p| HaskellPackage::parse(p).expect("a package"))
            .collect(),
        ..HaskellCompileOptions::default()
    }
}

fn compile(
    files: &[(&str, &str)],
    options: &HaskellCompileOptions,
) -> Result<mimoid::frontend_ir::FrontendCoreModule, String> {
    let files: Vec<SourceText> = files
        .iter()
        .map(|(path, text)| SourceText::utf8(*path, *text))
        .collect();
    let core = compile_program_with_options(&files, options)?.core;
    Ok(link_frontend_modules(&[core]).expect("link"))
}

fn matches(files: &[(&str, &str)], packages: &[&str], expected: &str) {
    let module = compile(files, &options(packages)).expect("the program should compile");
    assert_e2e_wasm_and_native(&[module], expected);
}

const fn native_target() -> TargetTriple {
    if cfg!(target_os = "macos") {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(target_arch = "aarch64") {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    }
}

const VERSION: &str = "module Main where
import Data.Version (showVersion)
import Paths_my_pkg (version)
main :: IO ()
main = putStrLn (showVersion version)
";

#[test]
fn adr0215_i1_data_version_matches_ghc() {
    matches(
        &[("Main.hs", include_str!("fixtures/adr0215/version.hs"))],
        &[],
        include_str!("fixtures/adr0215/version.txt"),
    );
    matches(
        &[("Main.hs", include_str!("fixtures/adr0215/read.hs"))],
        &[],
        include_str!("fixtures/adr0215/read.txt"),
    );
    matches(
        &[("Main.hs", include_str!("fixtures/adr0215/instances.hs"))],
        &[],
        include_str!("fixtures/adr0215/instances.txt"),
    );
}

/// `directories.txt` starts with the version of the package that cabal built.
#[test]
fn adr0215_i2_paths_version_matches_cabal() {
    let cabal = include_str!("fixtures/adr0215/directories.txt");
    let shown = cabal.lines().nth(2).expect("the version");
    matches(
        &[("Main.hs", VERSION)],
        &["my-pkg=0.1.0.0"],
        &format!("{shown}\n"),
    );
    matches(
        &[(
            "Main.hs",
            "module Main where
import Paths_my_pkg
import qualified Paths_1a as A
main :: IO ()
main = print (version, A.version)
",
        )],
        &["1a=0", "my-pkg=999999999.20"],
        "(Version {versionBranch = [999999999,20], versionTags = []},Version {versionBranch = [0], versionTags = []})\n",
    );
}

/// The directories from the environment, and the exception without them.
#[test]
fn adr0215_i3_directories_from_environment() {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0215_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let build = |name: &str, source: &str| {
        let module = compile(&[("Main.hs", source)], &options(&["my-pkg=0.1.0.0"]))
            .expect("the program should compile");
        let exe = dir.join(name);
        compile_to_host_native_exe(&module, native_target(), true, &exe).expect("link");
        exe
    };

    let exe = build(
        "directories",
        include_str!("fixtures/adr0215/directories.hs"),
    );
    let mut shown = String::new();
    for data in ["/tmp/dd", "/tmp/dd/", "", ".", "/"] {
        let out = Command::new(&exe)
            .env("my_pkg_bindir", "/b")
            .env("my_pkg_libdir", "/l")
            .env("my_pkg_dynlibdir", "/y")
            .env("my_pkg_datadir", data)
            .env("my_pkg_libexecdir", "/x")
            .env("my_pkg_sysconfdir", "/s")
            .output()
            .expect("run");
        assert!(out.status.success(), "{data:?}: {out:?}");
        shown.push_str(&format!("== {data}\n"));
        shown.push_str(&String::from_utf8(out.stdout).expect("UTF-8"));
    }
    assert_eq!(shown, include_str!("fixtures/adr0215/directories.txt"));

    let exe = build(
        "missing",
        "module Main where
import Control.Exception (try)
import Paths_my_pkg
import System.IO.Error (isDoesNotExistError)
main :: IO ()
main = mapM_ check [getBinDir, getLibDir, getDynLibDir, getDataDir, getLibexecDir, getSysconfDir, getDataFileName \"d.txt\"]
  where
    check get = do
      r <- try get
      putStrLn (either (show . isDoesNotExistError) id r)
",
    );
    let out = Command::new(&exe)
        .env_remove("my_pkg_datadir")
        .output()
        .expect("run");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "True\n".repeat(7),
        "{out:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn adr0215_i4_caller_paths_module_wins() {
    matches(
        &[
            ("Main.hs", VERSION),
            (
                "Paths_my_pkg.hs",
                "module Paths_my_pkg (version) where
import Data.Version
version :: Version
version = makeVersion [7]
",
            ),
        ],
        &["my-pkg=0.1.0.0"],
        "7\n",
    );
}

#[test]
fn adr0215_i5_unused_package_changes_nothing() {
    let main = &[("Main.hs", "main :: IO ()\nmain = print 1\n")];
    let bytes = |packages: &[&str]| {
        compile(main, &options(packages))
            .expect("the program should compile")
            .to_binary_bytes()
    };
    assert!(bytes(&["my-pkg=0.1.0.0"]) == bytes(&[]));
}

#[test]
fn adr0215_i6_option_errors() {
    for text in [
        "my-pkg",
        "=1.0",
        "my_pkg=1.0",
        "my-1=1.0",
        "my--pkg=1.0",
        "é=1.0",
        "my-pkg=1.x",
        "my-pkg=01",
        "my-pkg=+1",
        "my-pkg=1..2",
        "my-pkg=1234567890",
        "my-pkg=",
    ] {
        assert!(HaskellPackage::parse(text).is_err(), "{text}");
    }
    assert!(HaskellPackage::parse("my-pkg=999999999").is_ok());

    let main = &[("Main.hs", "main :: IO ()\nmain = print 1\n")];
    let error = compile(main, &options(&["a=1", "a=2"])).unwrap_err();
    assert_eq!(error, "the package 'a' is given twice");
    // The API gets the same checks.
    for (name, version) in [
        ("a_b", vec![1]),
        ("a", vec![]),
        ("a", vec![1, 1_000_000_000]),
    ] {
        let mut options = options(&[]);
        options.packages.push(HaskellPackage {
            name: name.to_owned(),
            version,
        });
        assert!(compile(main, &options).is_err(), "{options:?}");
    }

    let error = compile(&[("Main.hs", VERSION)], &options(&["other=1"])).unwrap_err();
    assert!(
        error.ends_with(
            "unknown module 'Paths_my_pkg'
note: cabal generates this module; pass --package <name>=<version> (ADR 0215)"
        ),
        "{error}"
    );

    let refused = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .args(["--package", "my_pkg=1.0", "Main.hs"])
        .output()
        .expect("run mimoid-hs");
    assert!(!refused.status.success());
    let error = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert!(error.contains("'my_pkg' is not the name"), "{error}");
}

/// An executable without the C host functions cannot read the environment.
#[test]
fn adr0215_i7_version_only_reads_no_environment() {
    let module = compile(&[("Main.hs", VERSION)], &options(&["my-pkg=0.1.0.0"]))
        .expect("the program should compile");
    let effects: Vec<&str> = module.host_effects.iter().map(|e| e.op.as_str()).collect();
    assert_eq!(effects, ["rt_hput_bytes"]);
    let native = CompileOptions {
        target: native_target(),
        emit: EmitKind::Exe,
        optimize: true,
        ..CompileOptions::default()
    };
    let exe = compile_frontend_core(&module, &native)
        .expect("an executable without C")
        .artifact;
    let path = std::env::temp_dir().join(format!("mimoid_adr0215_i7_{}", std::process::id()));
    std::fs::write(&path, exe).expect("write executable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let out = Command::new(&path).output().expect("run");
    let _ = std::fs::remove_file(&path);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0.1.0.0\n");
}
