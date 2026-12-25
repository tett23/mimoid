//! ADR 0308: a value that no case takes raises `Match_failure`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, output_wasip1_start, outputs_wasm_and_native,
};
use mimoid_ocaml::lower::FRONTEND;

fn compile(path: &str, source: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[SourceText::utf8(path, source)]).expect("compile OCaml")
}

fn assert_prints(source: &str, expected: &str) {
    assert_e2e_without_and_with_optimization(&compile("main.ml", source), expected);
}

/// `source` ends with `2` after writing `stdout` and the exception, on every target.
fn assert_raises(path: &str, source: &str, stdout: &str, exception: &str) {
    let mods = compile(path, source);
    let [wasm, native] = outputs_wasm_and_native(&mods);
    for run in [wasm, native, output_wasip1_start(&mods)] {
        let got = (
            String::from_utf8_lossy(&run.stdout).into_owned(),
            String::from_utf8_lossy(&run.stderr).into_owned(),
            run.status.code(),
        );
        let stderr = format!("Fatal error: exception {exception}\n");
        assert_eq!(got, (stdout.to_owned(), stderr, Some(2)), "{source}");
    }
}

/// The expected files are the output of `ocamlopt` 5.5.2.
#[test]
fn adr0308_i1_the_exception_has_the_position_of_ocaml() {
    assert_raises(
        "positions.ml",
        include_str!("data/adr0308-positions.ml"),
        include_str!("data/adr0308-positions.out"),
        "Match_failure(\"positions.ml\", 47, 4)",
    );
}

#[test]
fn adr0308_i1_false_guards_take_no_value() {
    assert_prints(
        "let g x = match x with n when n > 5 -> \"a\" | n when n < 2 -> \"b\"\n\
         let () = print_string (try g 3 with Match_failure _ -> \"none\")\n\
         let () = print_string (g 6)\n",
        "nonea",
    );
}

#[test]
fn adr0308_i2_an_unused_result_still_raises() {
    assert_prints(
        "let g x = match x with 1 -> 0\n\
         let () = try ignore (g 3); print_string \"after\" with Match_failure _ -> print_string \"raised\"\n",
        "raised",
    );
    assert_raises(
        "main.ml",
        "let g x = match x with 1 -> 0\nlet () = ignore (g 3); print_endline \"after\"\n",
        "",
        "Match_failure(\"main.ml\", 1, 10)",
    );
}

#[test]
fn adr0308_i3_other_exceptions_go_on() {
    assert_prints(
        "let f () = try raise Not_found with Failure _ -> 1\n\
         let () = print_int (try f () with Not_found -> 5)\n\
         let g x = match x with 1 -> 0\n\
         let () = print_int (try (try g 3 with Not_found -> 1) with Match_failure (_, line, _) -> line)\n",
        "53",
    );
}

#[test]
fn adr0308_i4_a_case_that_matches_gives_its_value() {
    assert_prints(
        "let g = function 1 -> \"one\" | _ -> \"other\"\n\
         let () = print_string (g 1); print_string (g 3)\n\
         let () = let (a, b) = (4, 5) in print_int (a + b)\n\
         let () : unit = print_string \"!\"\n",
        "oneother9!",
    );
}

#[test]
fn adr0308_i5_clean_up_runs_once() {
    assert_prints(
        "let g x = match x with 1 -> ()\n\
         let () = try Fun.protect ~finally:(fun () -> print_string \"fin\") (fun () -> g 3)\n\
         \x20 with Match_failure _ -> print_string \" out\"\n",
        "fin out",
    );
}
