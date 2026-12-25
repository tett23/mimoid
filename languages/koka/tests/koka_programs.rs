//! Programs whose expected outputs are those of Koka 3.2.9.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// The arguments without a name are computed first, then the named ones as they are written, and
/// then the default values (ADR 0076).
#[test]
fn arguments_are_computed_in_the_order_of_koka() {
    assert_prints(
        include_str!("koka_programs/order.kk"),
        include_str!("koka_programs/order.out"),
    );
}
