//! The escapes in the character and string literals mean what they mean in Idris 2 (checked with 0.8.0).

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(source).expect("compile"), expected);
}

#[test]
fn escapes_are_decoded() {
    assert_prints(
        r##"module Main

main : IO ()
main = do
  putStrLn "\65\xe9\o101\t\"\\\&1|"
  putStrLn #"a\n\#tb"#
  printLn (ord '\b')
  printLn (ord '\SOH')
"##,
        "A\u{e9}A\t\"\\1|\na\\n\tb\n8\n1\n",
    );
}

#[test]
fn strings_that_are_not_supported_stop_at_run_time() {
    for text in ["\"\"\"\n    a\n    \"\"\"", "\"a\\{s}\""] {
        let source =
            format!("module Main\n\nmain : IO ()\nmain = do\n  let s = \"b\"\n  putStrLn {text}\n");
        let mods = compile(&source).expect("compile");
        let ir = format!("{mods:?}");
        assert!(ir.contains("6:12: unsupported string"), "{ir}");
    }
}
