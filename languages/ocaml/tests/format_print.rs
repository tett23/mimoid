//! The functions of `Format` that print one value write what `string_of_float`, `print_float`
//! and the like write. The expected output is that of OCaml 5.5.2 for the same source.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native_bytes;
use mimoid_ocaml::lower::FRONTEND;

const SOURCE: &str = include_str!("data/format-print.ml");
const EXPECTED: &[u8] = include_bytes!("data/format-print.out");

#[test]
fn format_prints_numbers_characters_and_booleans_as_ocaml() {
    let mods =
        compile_program(&FRONTEND, &[SourceText::utf8("main.ml", SOURCE)]).expect("compile OCaml");
    assert_e2e_wasm_and_native_bytes(&mods, EXPECTED);
}
