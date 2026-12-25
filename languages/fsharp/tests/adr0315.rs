//! ADR 0315, 4: the copies `{ r with A.B = 1 }` of records. The expected output is that of .NET
//! SDK 8.0.428.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
}

#[test]
fn adr0315_i4_i5_copies_change_the_written_fields_in_order() {
    let modules = compile(include_str!("adr0315_copies.fs")).expect("the program compiles");
    assert_e2e_wasm_and_native(&modules, include_str!("adr0315_copies.txt"));
}

#[test]
fn adr0315_i4_a_copy_without_one_meaning_is_an_error() {
    let types = "type Inner = { V: int }\ntype Outer = { I: Inner; Inner: Inner }";
    for (fields, expected) in [
        ("I = o.I; I.V = 1", "the field `I` appears more than once"),
        ("I.V = 1; I.V = 2", "the field `V` appears more than once"),
        // The field `V` of the type `Inner` or of the field `Inner`
        ("Inner.V = 1", "unsupported expression"),
        ("I.Z = 1", "no record type has the fields `Z`"),
        ("Q = 1; Z = 2", "no record type has the fields `Q`, `Z`"),
    ] {
        let source = format!("module Main\n{types}\nlet f (o: Outer) = {{ o with {fields} }}\n");
        let error = compile(&source).expect_err(fields);
        assert!(error.contains(expected), "{fields}: {error}");
    }
}
