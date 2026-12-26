//! ADR 0197, section 7: `Read`, `Text.Read`, the parsers under them, and `deriving Read`. The
//! expected outputs are those of GHC 9.10.3.

mod ghc_programs;

use mimoid_hs::program::analyze_program;
use mimoid_lang_common::cli::SourceText;

const PROGRAMS: &str = include_str!("adr0197/read.txt");

/// `read (show x)` is `x` for the types that derive both classes.
#[test]
fn adr0197_i7_read_show_round_trip() {
    ghc_programs::check(PROGRAMS, "round trip");
}

#[test]
fn adr0197_i7_read_matches_ghc() {
    ghc_programs::check(PROGRAMS, "read");
}

fn error_of(source: &str) -> String {
    analyze_program(&[SourceText::utf8("Main.hs", source)])
        .err()
        .expect("the program should not compile")
}

#[test]
fn adr0197_i7_fields_that_cannot_be_read() {
    let e = error_of("data T = T (Int -> Int) deriving Read\nmain = return ()\n");
    assert!(e.contains("no instance for"), "{e}");
}

/// The names under the class are not in the Prelude of GHC.
#[test]
fn adr0197_i3_the_prelude_hides_the_parsers() {
    for name in ["readPrec", "readListPrec", "readP_to_S", "readS_to_Prec"] {
        let e = error_of(&format!("main = {name} `seq` return ()\n"));
        assert!(e.contains(name), "{e}");
    }
}

/// A program that does not read does not load the parsers.
#[test]
fn adr0197_a4_only_programs_that_read_load_the_parsers() {
    let has_read = |source: &str| {
        let (prog, _) = analyze_program(&[SourceText::utf8("Main.hs", source)])
            .unwrap_or_else(|e| panic!("{e}"));
        prog.ifaces.contains_key("GHC.Read")
    };
    assert!(!has_read("main = print 1\n"));
    assert!(!has_read(
        "import Data.IORef\nmain = newIORef 1 >>= readIORef >>= print\n"
    ));
    assert!(has_read("main = print (read \"1\" + 1)\n"));
    assert!(has_read("data T = T deriving (Read)\nmain = return ()\n"));
    assert!(!has_read(
        "import System.IO\nmain = getLine >>= hPutStrLn stderr\n"
    ));
    assert!(has_read(
        "import System.IO (readLn)\nmain = readLn >>= print . (+ 1)\n"
    ));
    assert!(has_read("main = print (lex \"a b\")\n"));
}
