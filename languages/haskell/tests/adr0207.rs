//! ADR 0207: `Data.Binary`, and the `do` blocks without a monad that its source has.
//!
//! The expected results are those of GHC 9.10.3 with binary 0.8.9.3.

mod ghc_programs;

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe};
use std::process::Command;

const PROGRAMS: &str = include_str!("adr0207/programs.txt");

#[test]
fn adr0207_i1_do_without_monad() {
    ghc_programs::check(PROGRAMS, "i1 ");
}

#[test]
fn adr0207_i2_monadic_do_is_unchanged() {
    ghc_programs::check(PROGRAMS, "i2 ");
}

fn binary(prefix: &str) {
    ghc_programs::check(include_str!("fixtures/binary/programs.txt"), prefix);
}

fn compile(source: &str) -> Result<FrontendCoreModule, String> {
    let sources = [SourceText::utf8("A.hs", source)];
    compile_program_with_options(&sources, &HaskellCompileOptions::default()).map(|out| out.core)
}

#[test]
fn adr0207_i3_get_matches_binary() {
    binary("get");
}

#[test]
fn adr0207_i4_put_matches_binary() {
    binary("put");
}

/// `instances-all` has the boundary values and pseudorandom values of every instance (A3).
#[test]
fn adr0207_i5_instances_round_trip() {
    binary("instances");
}

/// Every public function has the type that GHC gives.
#[test]
fn adr0207_a2_names_have_the_types_of_ghc() {
    compile(include_str!("fixtures/binary/names.hs")).expect("the names have the types");
}

/// Without `Generic` for the type (ADR 0210).
#[test]
fn adr0207_i6_missing_methods_are_errors() {
    for (methods, missing) in [("", "put"), (" where { put _ = return () }", "get")] {
        let error = compile(&format!(
            "import Data.Binary\ndata T = A\ninstance Binary T{methods}\n\
             main :: IO ()\nmain = print (encode A)\n"
        ))
        .expect_err("a method is missing");
        let expected = format!(
            "no instance for 'Generic T' (needed by the default definition of '{missing}')"
        );
        assert!(error.contains(&expected), "{error}");
    }
}

/// `encodeFile`, `decodeFile` and `decodeFileOrFail`, with a file of more than one chunk.
#[test]
fn adr0207_i5_files_match_binary() {
    let target = if cfg!(target_os = "macos") {
        mimoid::TargetTriple::Aarch64AppleDarwin
    } else if cfg!(target_arch = "aarch64") {
        mimoid::TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        mimoid::TargetTriple::X86_64UnknownLinuxGnu
    };
    let dir = std::env::temp_dir().join(format!("mimoid_hs_adr0207_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let module = compile(include_str!("fixtures/binary/files.hs")).expect("compile");
    let exe = dir.join("main");
    compile_to_host_native_exe(&module, target, true, &exe).expect("link");
    let out = Command::new(&exe).current_dir(&dir).output().expect("run");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        include_str!("fixtures/binary/files.txt")
    );
}

/// A program that does not import the modules does not load them.
#[test]
fn adr0207_i8_no_change_without_binary() {
    let names = format!(
        "{:?}",
        compile("main :: IO ()\nmain = print 1\n").expect("compile")
    );
    for part in ["Data.Binary", "Decoder", "PutM"] {
        assert!(!names.contains(part), "{part}");
    }
}
