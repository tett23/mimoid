//! ADR 0307 for OCaml: patterns of floating-point numbers, and forms that lost a part of the
//! program.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;

/// The output of OCaml 5.5.2.
#[test]
fn adr0307_i4_patterns_of_floats_match_ocaml() {
    let src = r#"let f x = match x with 1.5 -> "a" | -2.5 -> "b" | 0. -> "z" | 1e3 -> "k" | _ -> "_"
let g = function (Some 0.5, 2) -> 1 | (Some x, _) when x > 1. -> 2 | _ -> 3
let () =
  List.iter (fun x -> print_string (f x)) [ 1.5; -2.5; 2.5; 0.; -0.; 1000.; nan; 9.5 ];
  print_int (g (Some 0.5, 2)); print_int (g (Some 1.5, 2)); print_int (g (None, 2))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("main.ml"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "ab_zzk__123");
}

/// A module in an expression keeps only the identity of its one constructor (ADR 0114).
#[test]
fn adr0307_i1_a_first_class_module_that_would_lose_a_part_is_an_error() {
    for module in [
        "F",
        "struct type exn += E type exn += G end",
        "struct type exn += E let x = 1 end",
    ] {
        let src = format!(
            "module type S = sig type exn += E end\n\
             module F = struct type exn += E end\n\
             let g (module M : S) e = match e with M.E -> 1 | _ -> 2\n\
             let () = print_int (g (module {module}) Not_found)\n"
        );
        let err = compile_program(&FRONTEND, &[(Path::new("main.ml"), &src)])
            .expect_err("must not compile");
        let want = format!("main.ml:4:23: unsupported first-class module `(module {module})`");
        assert!(err.contains(&want), "{err}");
    }
}
