//! A program may define the operators and the functions of the standard library again. Each
//! expected output is the one of `ocamlopt`.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_ocaml::lower::FRONTEND;
use std::fmt::Write;

fn assert_prints(files: &[(&str, &str)], expected: &str) {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(path, text)| SourceText::utf8(path, *text))
        .collect();
    let mods = compile_program(&FRONTEND, &sources).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

/// A name with an expression that uses it.
const NAMES: &[(&str, &str)] = &[
    ("( = )", "1 = 1"),
    ("( == )", "1 == 1"),
    ("( <> )", "1 <> 1"),
    ("( != )", "1 != 1"),
    ("( < )", "1 < 2"),
    ("( <= )", "1 <= 2"),
    ("( > )", "1 > 2"),
    ("( >= )", "1 >= 2"),
    ("( @ )", "[1] @ [2]"),
    ("( ^ )", "\"a\" ^ \"b\""),
    ("( + )", "1 + 2"),
    ("( - )", "1 - 2"),
    ("( * )", "1 * 2"),
    ("( / )", "1 / 2"),
    ("( mod )", "1 mod 2"),
    ("( land )", "1 land 2"),
    ("( lor )", "1 lor 2"),
    ("( lxor )", "1 lxor 2"),
    ("( lsl )", "1 lsl 2"),
    ("( lsr )", "1 lsr 2"),
    ("( asr )", "1 asr 2"),
    ("( +. )", "1. +. 2."),
    ("( -. )", "1. -. 2."),
    ("( *. )", "1. *. 2."),
    ("( /. )", "1. /. 2."),
    ("( ** )", "1. ** 2."),
    ("( && )", "true && false"),
    ("( || )", "true || false"),
    ("( |> )", "1 |> succ"),
    ("( @@ )", "succ @@ 1"),
    ("( := )", "(ref 1) := 2"),
    ("( ! )", "!(ref 1)"),
    ("( ~- )", "- (succ 1)"),
    ("( ~-. )", "-. (float_of_int 1)"),
    ("( ~+ )", "+ (succ 1)"),
    ("( ~+. )", "+. (float_of_int 1)"),
    ("not", "not true"),
    ("compare", "compare 1 2"),
    ("min", "min 1 2"),
    ("max", "max 1 2"),
    ("fst", "fst (1, 2)"),
    ("snd", "snd (1, 2)"),
    ("ref", "ref 1"),
    ("incr", "incr (ref 1)"),
    ("decr", "decr (ref 1)"),
    ("ignore", "ignore 1"),
    ("abs", "abs 1"),
    ("succ", "succ 1"),
    ("pred", "pred 1"),
    ("raise", "raise Not_found"),
    ("failwith", "failwith \"a\""),
    ("invalid_arg", "invalid_arg \"a\""),
    ("exit", "exit 1"),
    ("int_of_float", "int_of_float 1."),
    ("float_of_int", "float_of_int 1"),
    ("float", "float 1"),
    ("truncate", "truncate 1."),
    ("string_of_int", "string_of_int 1"),
    ("int_of_char", "int_of_char 'a'"),
    ("char_of_int", "char_of_int 97"),
    ("format_of_string", "format_of_string \"a\""),
    ("print_int", "print_int 1"),
    ("print_string", "print_string \"a\""),
    ("print_char", "print_char 'a'"),
    ("print_endline", "print_endline \"a\""),
    ("print_newline", "print_newline ()"),
];

const SHOW: &str = "let show = print_int\n";

/// How many arguments the expression gives.
fn arity(name: &str) -> usize {
    let one = ["( ! )", "( ~- )", "( ~-. )", "( ~+ )", "( ~+. )"];
    let two = ["compare", "min", "max"];
    if two.contains(&name) || (name.starts_with('(') && !one.contains(&name)) {
        2
    } else {
        1
    }
}

/// Print a number for each name: `form` gives the text that prints `use` with the name
/// defined as `fun _ _ -> number`.
fn assert_all(form: impl Fn(&str, &str, &str, &str, usize) -> String) {
    // One program for a few names, so that a failure tells which.
    for (group, names) in NAMES.chunks(16).enumerate() {
        let mut source = SHOW.to_owned();
        let mut expected = String::new();
        for (i, (name, example)) in names.iter().enumerate() {
            let number = 100 * (group + 1) + i;
            let params = if arity(name) == 2 { "_ _" } else { "_" };
            source.push_str(&form(name, params, &number.to_string(), example, i));
            write!(expected, "{number}").unwrap();
        }
        assert_prints(&[("main.ml", &source)], &expected);
    }
}

#[test]
fn a_top_level_definition() {
    // In a module of its own, so that the next name does not see it.
    assert_all(|name, params, number, example, i| {
        format!(
            "module M{i} = struct let {name} = fun {params} -> {number} let () = show ({example}) end\n"
        )
    });
    assert_prints(
        &[(
            "main.ml",
            "let a = 3 + 4\nlet ( + ) a b = a * b\nlet () = print_int a; print_int (3 + 4)\n\
             let ( + ) a b = Stdlib.( + ) a b\nlet () = print_int (3 + 4)\n",
        )],
        "7127",
    );
}

#[test]
fn a_local_definition() {
    assert_all(|name, params, number, example, _| {
        format!("let () = show (let {name} = fun {params} -> {number} in {example})\n")
    });
    assert_prints(
        &[(
            "main.ml",
            "let f k = let ( + ) a b = a * b * k in 3 + 4\nlet () = print_int (f 2); print_int (3 + 4)\n",
        )],
        "247",
    );
}

#[test]
fn a_parameter() {
    assert_all(|name, params, number, example, _| {
        format!("let () = show ((fun {name} -> {example}) (fun {params} -> {number}))\n")
    });
}

#[test]
fn a_definition_of_an_opened_module() {
    assert_all(|name, params, number, example, i| {
        format!(
            "module M{i} = struct let {name} = fun {params} -> {number} end\n\
             let () = show (let open M{i} in {example}); ()\n"
        )
    });
    let ops = "let ( + ) a b = a * b\nlet not x = x\nlet compare _ _ = 5\n";
    let main = "let () = print_int (3 + 4)\nopen Ops\n\
        let () = print_int (3 + 4); print_int (if not true then compare 1 1 else 0)\n";
    assert_prints(&[("main.ml", main), ("ops.ml", ops)], "7125");
    let main = "include Ops\nlet () = print_int (3 + 4); print_int Ops.(3 + 5)\n";
    assert_prints(&[("main.ml", main), ("ops.ml", ops)], "1215");
}

#[test]
fn an_inner_module_sees_the_outer_definition() {
    assert_prints(
        &[(
            "main.ml",
            "let ( ^ ) a _ = a\nmodule M = struct let s = \"a\" ^ \"b\" let ( ^ ) _ b = b let t = \"a\" ^ \"b\" end\n\
             let () = print_string M.s; print_string M.t; print_string (\"a\" ^ \"b\")\n",
        )],
        "aba",
    );
}

#[test]
fn constants_keep_their_sign() {
    assert_prints(
        &[(
            "main.ml",
            "let ( ~- ) x = x * 10\nlet () = let x = 2 in print_int (-1); print_int (-x); print_int (3 - 1)\n",
        )],
        "-1202",
    );
}

#[test]
fn indices_call_the_module_in_scope() {
    assert_prints(
        &[(
            "main.ml",
            "let () = let a = [|1; 2|] in a.(0) <- 5; print_int a.(0)\n\
             module Array = struct let get _ i = i * 2 let set _ i v = print_int (i + v) end\n\
             let () = let a = [|1; 2|] in a.(0) <- 7; print_int a.(4)\n\
             let () = print_char \"ab\".[1]\n\
             module String = struct let get s i = s ^ string_of_int i end\n\
             let () = print_string \"ab\".[1]\n",
        )],
        "578bab1",
    );
}

#[test]
fn format_functions_defined_again() {
    assert_prints(
        &[(
            "main.ml",
            "module Format = struct let pp_print_float _ _ = 4 let pp_print_list _ _ _ _ = 5 let printf _ = 6 end\n\
             module Printf = struct let sprintf _ _ = 7 end\n\
             let () = print_int (Format.pp_print_float 1 2.); print_int (Format.pp_print_list 1 2 3 4);\n\
             \x20 print_int (Format.printf \"x\"); print_int (Printf.sprintf \"%d\" 1)\n",
        )],
        "4567",
    );
}

#[test]
fn a_module_is_visible_after_its_definition() {
    assert_prints(
        &[(
            "main.ml",
            "let () = print_int (Array.get [|7; 8|] 1)\n\
             module Array = struct include Array let get a i = get a i * 2 let two a = Array.length a * 2 end\n\
             let () = print_int (Array.get [|7; 8|] 1); print_int (Array.two [|1|])\n\
             module M = struct\n\
             \x20 let v = List.length [1]\n\
             \x20 module List = struct let length _ = 9 end\n\
             \x20 let w = List.length [1]\n\
             end\n\
             let () = print_int M.v; print_int M.w; print_int (List.length [1; 2; 3])\n",
        )],
        "8162193",
    );
}

/// A module defines again what an included functor brings, as `Hashtbl.Make` does.
#[test]
fn a_name_defined_after_an_included_functor_replaces_it() {
    assert_prints(
        &[(
            "main.ml",
            "module F (X : sig val n : int end) = struct let a = X.n let b () = a + 1 let c = b () * 2 end\n\
             module G (X : sig val n : int end) = struct include F (X) let a = 100 let d = b () + a end\n\
             module M = struct\n\
             \x20 include G (struct let n = 5 end)\n\
             \x20 let before = b ()\n\
             \x20 let b () = 7\n\
             \x20 let z = b () + a + c\n\
             end\n\
             include F (struct let n = 50 end)\n\
             let v = a\n\
             let a = 1\n\
             let () = Printf.printf \"%d %d %d %d %d %d %d %d\\n\" M.a (M.b ()) M.before M.z M.d M.c v a\n",
        )],
        "100 7 6 119 106 12 50 1\n",
    );
}

/// Other modules would find the first definition, so this stops with an error.
#[test]
fn a_name_defined_before_an_included_functor_that_defines_it_is_an_error() {
    let src = "module F (X : sig val n : int end) = struct let a = X.n end\n\
         module M = struct let a = 1 include F (struct let n = 2 end) end\n\
         let () = print_int M.a\n";
    let err = compile_program(&FRONTEND, &[(std::path::Path::new("main.ml"), src)])
        .expect_err("must fail");
    assert!(
        err.contains("2:29: unsupported include: the functor defines `a` again"),
        "{err}"
    );
}
