//! The Foreign.C umbrella makes the existing component names available.
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

#[test]
fn foreign_c_reexports_cint() {
    let source = "module Main where\nimport Foreign.C (CInt)\nmain = print (42 :: CInt)\n";
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, "42\n");
}
