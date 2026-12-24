//! ADR 0212: `System.FilePath` and `System.Directory` follow GHC.
//!
//! The expected results are those of GHC 9.10.3 with filepath 1.5.4.0.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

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
