//! Effect handlers without and with optimization. The expected output is that of OCaml 5.5.2.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;

#[test]
fn handlers_run_without_and_with_optimization() {
    let source = include_str!("effects/handlers.ml");
    let mods = compile_program(&FRONTEND, &[(Path::new("main.ml"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, include_str!("effects/handlers.out"));
}
