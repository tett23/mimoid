//! ADR 0107: OCaml `PrimitiveDecl` tabled mapping and lazy-error stub lowering.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};
use mimoid_ocaml::lower::FRONTEND;

fn compile_ocaml_sources(
    sources: &[(&str, &str)],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let owned: Vec<(String, String)> = sources
        .iter()
        .map(|(p, s)| ((*p).to_owned(), (*s).to_owned()))
        .collect();
    std::thread::Builder::new()
        .stack_size(128 * 1024 * 1024)
        .spawn(move || {
            let inputs: Vec<SourceText> = owned
                .into_iter()
                .map(|(p, s)| SourceText::utf8(p, s))
                .collect();
            compile_program(&FRONTEND, &inputs)
        })
        .expect("spawn compile")
        .join()
        .expect("join compile")
}

#[test]
fn adr0107_i1_ocaml_caml_primitive_uses_tabled_impl() {
    let mods = compile_ocaml_sources(&[(
        "main.ml",
        r#"external f : string -> int = "caml_int_of_string"
let () = print_int (f "42")
"#,
    )])
    .expect("compile caml_int_of_string");
    assert_e2e_wasm_and_native(&mods, "42");
}

#[test]
fn adr0107_i2_unused_unimplemented_external_compiles_and_runs() {
    let mods = compile_ocaml_sources(&[(
        "main.ml",
        r#"external g : int -> int = "caml_unknown_stub"
let h x = x + 1
let () = print_int (h 1)
"#,
    )])
    .expect("compile module with unused unimplemented external");
    assert_e2e_wasm_and_native(&mods, "2");
}

#[test]
fn adr0107_i3_called_unimplemented_external_traps_with_message() {
    let mods = compile_ocaml_sources(&[(
        "main.ml",
        r#"external g : int -> int = "caml_unknown_stub"
let () = print_int (g 1)
"#,
    )])
    .expect("compile module calling unimplemented external");
    assert_e2e_wasm_and_native_traps(&mods, "unsupported external `caml_unknown_stub`");
}
