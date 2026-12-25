//! ADR 0206: `Data.Vector` gives the results of vector 0.13.2.0. The `.expected` files are the
//! output of GHC 9.10.3 with that package.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_in_limited_memory, assert_e2e_wasm_and_native};
use std::process::Command;

fn assert_output(program: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", program)]).expect("compile_program");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// The parts of a file whose headers are the lines that start with `@@`.
fn sections(file: &str) -> impl Iterator<Item = (&str, &str)> {
    file.split("@@")
        .skip(1)
        .map(|s| s.split_once('\n').expect("a header and a body"))
}

const BOXED: [&str; 2] = [
    include_str!("fixtures/vector/boxed.txt"),
    include_str!("fixtures/vector/boxed.expected"),
];
const MUTABLE: [&str; 2] = [
    include_str!("fixtures/vector/mutable.txt"),
    include_str!("fixtures/vector/mutable.expected"),
];

/// Run programs of `file` after `change`, and compare their output with that of GHC.
fn assert_programs(file: [&str; 2], names: &[&str], change: impl Fn(&str) -> String) {
    let mut ran = 0;
    for ((name, program), (output_name, output)) in sections(file[0]).zip(sections(file[1])) {
        assert_eq!(name, output_name);
        if names.contains(&name) {
            assert_output(&change(program), output);
            ran += 1;
        }
    }
    assert_eq!(ran, names.len());
}

fn assert_boxed(names: &[&str]) {
    assert_programs(BOXED, names, str::to_owned);
}

fn compile_error(program: &str) -> String {
    compile_program(&[SourceText::utf8("Main.hs", program)])
        .expect_err("an error")
        .to_string()
}

#[test]
fn adr0206_i1_matches_vector() {
    assert_boxed(&[
        "boxed-basics",
        "boxed-instances",
        "boxed-negative-sizes",
        "boxed-monadic",
        "fold-variants",
        "monadic-functions",
        "classes",
    ]);
}

#[test]
fn adr0206_i1_mutable_vectors_match_vector() {
    assert_programs(
        MUTABLE,
        &["mutable-functions", "permutations", "prim-monads"],
        str::to_owned,
    );
}

/// Every other function, at least once.
#[test]
fn adr0206_i1_all_functions_match_vector() {
    assert_boxed(&["functions"]);
}

/// The program prints how many functions it checks, and then each difference.
#[test]
fn adr0206_i1_functions_agree_with_lists() {
    assert_output(include_str!("fixtures/vector/lists.hs"), "61\n");
}

#[test]
fn adr0206_a2_public_names_have_the_types_of_vector() {
    assert_output(include_str!("fixtures/vector/names.hs"), "names\n");
    assert_output(include_str!("fixtures/vector/other-names.hs"), "names\n");
}

/// The names that need `Data.Vector.Generic` or primitive are errors where they are used.
#[test]
fn adr0206_i1_missing_names_are_errors() {
    let import = compile_error("import Data.Vector (convert)\nmain :: IO ()\nmain = return ()\n");
    assert!(import.contains("convert"), "{import}");
    let name = compile_error(
        "import qualified Data.Vector as V\nmain :: IO ()\nmain = print (V.length (V.convert (V.fromList \"a\")))\n",
    );
    assert!(name.contains("V.convert"), "{name}");
}

#[test]
fn adr0206_i2_laziness_of_each_module() {
    assert_boxed(&["boxed-is-lazy", "laziness"]);
    assert_programs(MUTABLE, &["mutable-laziness"], str::to_owned);
}

/// A copy of the vector for each `drop` would write 80 GB.
#[test]
fn adr0206_i3_slices_do_not_copy() {
    let program = r#"import qualified Data.Vector as V
main :: IO ()
main = do
  let go :: Int -> V.Vector Int -> V.Vector Int
      go n v = if n == 0 then v else let w = V.drop 1 v in w `seq` go (n - 1) w
      v = go 10000 (V.replicate 1000000 7)
      keep = [V.slice i 900000 v | i <- [0 .. 999]]
  print (V.length v, V.head v, sum (map V.length keep), sum (map V.last keep))
"#;
    let mods = compile_program(&[SourceText::utf8("Main.hs", program)]).expect("compile_program");
    assert_e2e_in_limited_memory(&mods, "(990000,7,900000000,7000)\n");
}

/// `freeze` and `thaw` copy, and the `unsafe` functions share the array.
#[test]
fn adr0206_i4_freeze_copies() {
    assert_programs(MUTABLE, &["freeze-copies"], str::to_owned);
}

#[test]
fn adr0206_i5_error_messages() {
    assert_boxed(&["boxed-errors", "errors"]);
    assert_programs(MUTABLE, &["mutable-errors"], str::to_owned);
}

#[test]
fn adr0206_i6_generated_files_are_current() {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/gen-vector.py");
    let out = Command::new("python3")
        .args([script, "--check"])
        .output()
        .expect("run python3");
    assert!(out.status.success(), "{out:?}");
}

/// A program that does not import `Data.Vector` does not load it.
#[test]
fn adr0206_i7_no_change_without_vector() {
    let mods = compile_program(&[SourceText::utf8(
        "Main.hs",
        "import Data.Array\nmain :: IO ()\nmain = print (listArray (0, 1) \"ab\" ! 1)\n",
    )])
    .expect("compile_program");
    for module in &mods {
        for f in &module.funcs {
            assert!(!f.name.contains("Data.Vector"), "{}", f.name);
        }
    }
    let generic = compile_error("import Data.Vector.Generic\nmain :: IO ()\nmain = return ()\n");
    assert!(generic.contains("Data.Vector.Generic"), "{generic}");
}

/// The `NFData` instances are there when a program also imports `Control.DeepSeq` (ADR 0211).
#[test]
fn adr0206_i1_rnf_evaluates_the_elements() {
    let program = r#"import Control.DeepSeq
import Control.Exception
import qualified Data.Vector as V
main :: IO ()
main = do
  print (rnf (V.fromList [1, 2 :: Int]))
  r <- try (evaluate (rnf (V.fromList [[1], [error "deep" :: Int]])))
  putStrLn (either (\(ErrorCall m) -> m) show r)
"#;
    assert_output(program, "()\ndeep\n");
}
