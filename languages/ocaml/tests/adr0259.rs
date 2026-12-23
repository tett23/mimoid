//! ADR 0259: no handler of an OCaml program catches the call of an unimplemented `external`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use mimoid_ocaml::lower::FRONTEND;

const EXTERNAL: &str = "external g : int -> string = \"caml_unknown_stub\"\n";
const MESSAGE: &str = "unsupported external `caml_unknown_stub`\n";

fn compile(body: &str) -> Vec<FrontendCoreModule> {
    let source = format!("{EXTERNAL}{body}");
    std::thread::Builder::new()
        .stack_size(128 * 1024 * 1024)
        .spawn(move || {
            compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)])
                .expect("compile OCaml")
        })
        .expect("spawn compile")
        .join()
        .expect("join compile")
}

#[test]
fn adr0259_i1_a_handler_does_not_catch_an_unsupported_external() {
    let mods = compile("let () = print_string (try g 1 with _ -> \"caught\")\n");
    assert_e2e_stops_after(&mods, MESSAGE);
}

#[test]
fn adr0259_i1_a_handler_that_selects_exceptions_does_not_crash() {
    let mods =
        compile("let () = print_string (try g 1 with Not_found -> \"NF\" | Failure m -> m)\n");
    assert_e2e_stops_after(&mods, MESSAGE);
}

#[test]
fn adr0259_i2_nested_handlers_write_the_message_once() {
    let mods =
        compile("let () = print_string (try (try g 1 with _ -> \"inner\") with _ -> \"outer\")\n");
    assert_e2e_stops_after(&mods, MESSAGE);
}

#[test]
fn adr0259_i2_earlier_output_is_kept() {
    let mods = compile("let () = print_string \"a\"; print_string (g 1)\n");
    assert_e2e_stops_after(&mods, &format!("a{MESSAGE}"));
}

#[test]
fn adr0259_i3_an_unused_result_still_stops() {
    let mods = compile("let () = ignore (g 1); print_string \"after\"\n");
    assert_e2e_stops_after(&mods, MESSAGE);
}

#[test]
fn adr0259_i4_an_uncalled_external_changes_nothing() {
    let mods = compile("let unused x = g x\nlet () = print_string \"ok\"\n");
    assert_e2e_without_and_with_optimization(&mods, "ok");
}
