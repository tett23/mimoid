use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_ocaml::lower::FRONTEND;

#[test]
fn root_adr0362_i1_i2_i3_a1_variant_identity_and_payload() {
    let modules = compile_program(
        &FRONTEND,
        &[
            SourceText::utf8("main.ml", "let () = match A.value with `Other -> print_int 0 | `Span (x, y) -> print_int (x + y) | _ -> print_int 9"),
            SourceText::utf8("a.ml", "let value = `Span (1, 2)"),
        ],
    ).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "3");
}

#[test]
fn root_adr0362_i4_a1_default_variant_argument() {
    let source = "let choose ?(which = `All) () = match which with `All -> 1 | `Left -> 2 | _ -> 0\nlet () = print_int (choose ()); print_int (choose ~which:`Left ())";
    let modules =
        compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "12");
}
