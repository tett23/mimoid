//! ADR 0278: `exception` cases of `match`, and exceptions that no case takes.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{assert_e2e_without_and_with_optimization, assert_wasip1};
use mimoid_ocaml::lower::FRONTEND;

fn try_compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)])
}

fn assert_prints(source: &str, expected: &str) {
    let mods = try_compile(source).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&mods, expected);
    assert_wasip1(&mods, expected);
}

#[test]
fn adr0278_i1_exception_cases_match_in_order() {
    assert_prints(
        "let () = print_int (match failwith \"x\" with n -> n | exception Not_found -> 1 | exception Failure _ -> 2)\n\
         let () = print_int (match failwith \"x\" with\n\
         \x20 | exception Failure s when String.equal s \"y\" -> 1 | n -> n | exception _ -> 2)\n\
         let () = print_int (match failwith \"y\" with\n\
         \x20 | exception Failure s when String.equal s \"y\" -> 1 | n -> n | exception _ -> 2)\n\
         let () = print_int (match raise Not_found with n -> n | exception (Failure _ | Not_found) -> 3)\n",
        "2213",
    );
}

#[test]
fn adr0278_i2_values_skip_exception_cases() {
    assert_prints(
        "let () = print_int (match 1 with exception Not_found -> 9 | n -> n)\n\
         let () = print_int (match Some 2 with exception _ -> 9 | None -> 0 | Some n -> n)\n",
        "12",
    );
}

#[test]
fn adr0278_i3_unmatched_exceptions_reach_the_outer_handler() {
    assert_prints(
        "let () = print_int (try (try raise Not_found with Failure _ -> 1) with Not_found -> 2)\n\
         let () = print_int (try (match raise Not_found with n -> n | exception Failure _ -> 1) with Not_found -> 3)\n\
         exception E of int\n\
         let () = print_int (try (try (try raise (E 5) with Not_found -> 1) with Failure _ -> 2) with E n -> n)\n\
         let () = print_int (match (try raise (E 6) with E 5 -> 1) with n -> n | exception E n -> n)\n",
        "2356",
    );
}

#[test]
fn adr0278_i4_bodies_are_outside_the_handler() {
    assert_prints(
        "let () = print_int (try (match 1 with _ -> raise Not_found | exception Not_found -> 9) with Not_found -> 1)\n\
         let () = print_int (try (match 1 with\n\
         \x20 | _ when raise Not_found -> 7 | _ -> 8 | exception Not_found -> 9) with Not_found -> 2)\n\
         let () = print_int (try (match failwith \"a\" with\n\
         \x20 | n -> n | exception Failure _ -> raise Not_found | exception Not_found -> 9) with Not_found -> 3)\n",
        "123",
    );
}

#[test]
fn adr0278_i5_bodies_are_tail_calls() {
    assert_prints(
        "let rec go n = match n with 0 -> 0 | exception Not_found -> 1 | _ -> go (n - 1)\n\
         let () = print_int (go 10_000_000)\n\
         let rec up n = match if n = 0 then raise Not_found else n with\n\
         \x20 | 1 -> 7 | n -> up (n - 1) | exception Not_found -> up 1_000_000\n\
         let () = print_int (up 0)\n",
        "07",
    );
}

#[test]
fn adr0278_i6_or_patterns_join_values_and_exceptions() {
    let f = |cases: &str| {
        format!(
            "let f g = match g () with {cases}\n\
             let () = print_int (f (fun () -> raise Not_found)); print_int (f (fun () -> None));\n\
             \x20 print_int (f (fun () -> Some 2)); print_int (f (fun () -> failwith \"\"))\n"
        )
    };
    for cases in [
        "None | exception Not_found -> 1 | Some n -> n | exception _ -> 3",
        "(None | exception Not_found) -> 1 | Some n -> n | exception _ -> 3",
        "exception Not_found | None -> 1 | exception Failure _ -> 3 | Some n -> n",
    ] {
        assert_prints(&f(cases), "1123");
    }
}

#[test]
fn adr0278_i7_matches_without_exception_cases_do_not_change() {
    let text = |source: &str| {
        let mods = try_compile(source).expect("compile");
        let f = mods[0].funcs.iter().find(|f| f.name == "Main__f");
        format!("{:?}", f.expect("Main__f"))
    };
    let plain = text("let f x = match x with 0 -> 1 | n -> n\nlet () = print_int (f 0)\n");
    assert!(
        !plain.contains("_Returned") && !plain.contains("TryCatch"),
        "{plain}"
    );
    let both = text(
        "let f x = match x with 0 -> 1 | n -> n | exception _ -> 2\nlet () = print_int (f 0)\n",
    );
    assert!(both.contains("_Returned"));
}

#[test]
fn adr0278_i8_misplaced_exception_patterns_are_errors() {
    for (source, expected) in [
        (
            "let x = match 1 with exception _ -> 2",
            "main.ml:1:9: match without a value case",
        ),
        (
            "let x = match Some 1 with Some (exception _) -> 2 | _ -> 3",
            "main.ml:1:33: unsupported exception pattern `exception _`",
        ),
        (
            "let x = try 1 with exception Not_found -> 2",
            "main.ml:1:20: unsupported exception pattern `exception Not_found`",
        ),
        (
            "let f = function exception Not_found -> 2 | n -> n",
            "main.ml:1:18: unsupported exception pattern `exception Not_found`",
        ),
        (
            "let f x = let (exception Not_found) = x in 2",
            "main.ml:1:16: unsupported exception pattern `exception Not_found`",
        ),
    ] {
        match try_compile(source) {
            Ok(_) => panic!("no error for {source}"),
            Err(e) => assert_eq!(e, expected, "{source}"),
        }
    }
}
