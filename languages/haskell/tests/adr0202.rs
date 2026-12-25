//! ADR 0202: the Haskell that the source of the package time needs, and the modules made from it.
//!
//! The expected results are those of GHC 9.10.3 with time 1.12.2.

mod ghc_programs;

use mimoid::{CompileOptions, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use std::process::Command;

const PROGRAMS: &str = include_str!("adr0202/programs.txt");

#[test]
fn adr0202_i1_exponent_without_point() {
    ghc_programs::check(PROGRAMS, "exponent");
}

#[test]
fn adr0202_i2_pattern_keyword_in_lists() {
    ghc_programs::check(PROGRAMS, "pattern");
}

#[test]
fn adr0202_i3_derived_ix() {
    ghc_programs::check(PROGRAMS, "ix");
}

#[test]
fn adr0202_i4_pattern_builder_with_fewer_arguments() {
    ghc_programs::check(PROGRAMS, "builder");
}

/// The programs for the calendar, the clock, the formats and `Data.Fixed`. `all-days` is A2.
fn time(prefix: &str) {
    ghc_programs::check(include_str!("fixtures/time/programs.txt"), prefix);
}

#[test]
fn adr0202_i4_matches_time_and_fixed() {
    time("");
}

/// Every public function has the type that GHC gives.
#[test]
fn adr0202_i4_names_have_the_types_of_ghc() {
    compile(include_str!("fixtures/time/names.hs")).expect("the names have the types");
}

fn compile(source: &str) -> Result<mimoid::frontend_ir::FrontendCoreModule, String> {
    let sources = [SourceText::utf8("A.hs", source)];
    compile_program_with_options(&sources, &HaskellCompileOptions::default()).map(|out| out.core)
}

/// The imports of the wasm module, which Node.js reads.
fn wasm_imports(source: &str) -> String {
    let options = CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        ..CompileOptions::default()
    };
    let wasm = compile_frontend_core(&compile(source).expect("compile"), &options).expect("wasm");
    let file = std::env::temp_dir().join(format!(
        "mimoid_hs_adr0202_{}_{}.wasm",
        std::process::id(),
        source.len()
    ));
    std::fs::write(&file, wasm.wasm).expect("write");
    let script = "const m = new WebAssembly.Module(require('fs').readFileSync(process.argv[1]));\
                  console.log(WebAssembly.Module.imports(m).map(i => i.module + ' ' + i.name).sort().join('\\n'))";
    let out = Command::new("node")
        .args(["-e", script])
        .arg(&file)
        .output()
        .expect("node");
    let _ = std::fs::remove_file(&file);
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).expect("UTF-8")
}

#[test]
fn adr0202_i5_no_host_effect() {
    let plain = wasm_imports("main :: IO ()\nmain = print 1\n");
    let time = wasm_imports(
        "import Data.Time\n\
         main :: IO ()\n\
         main = print (addUTCTime 90 (UTCTime (fromGregorian 2026 12 23) 3661), \
         formatTime defaultTimeLocale \"%Y-%m-%d %a\" (fromGregorian 2026 12 23))\n",
    );
    assert_eq!(time, plain);
}

/// The functions that read the clock and the time zone of the machine are not there.
#[test]
fn adr0202_i5_the_clock_is_not_public() {
    for name in [
        "getCurrentTime",
        "getTimeZone",
        "getCurrentTimeZone",
        "getZonedTime",
        "utcToLocalZonedTime",
    ] {
        let error = compile(&format!(
            "import Data.Time\nmain :: IO ()\nmain = {name} `seq` print 1\n"
        ))
        .expect_err("the name is not there");
        assert!(error.contains(name), "{name}: {error}");
    }
}

/// A program that does not import the modules does not load them.
#[test]
fn adr0202_i7_no_change_without_time() {
    let names = format!(
        "{:?}",
        compile("main :: IO ()\nmain = print 1\n").expect("compile")
    );
    for part in ["Data.Time", "Data.Fixed", "Gregorian"] {
        assert!(!names.contains(part), "{part}");
    }
}
