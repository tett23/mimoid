//! Local functions that call one another and capture variables of the enclosing function.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;

fn check(src: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("main.ml"), src)]).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn nonrecursive_function_right_hand_sides_see_outer_bindings() {
    check(
        r#"
let read data =
  let data i = Array.unsafe_get data i in
  data 1

let read_both data =
  let data i = Array.unsafe_get data i
  and sibling () = Array.unsafe_get data 1 in
  data 0 + sibling ()

let () = print_int (read [|0; 42|]); print_int (read_both [|20; 22|])
"#,
        "4242",
    );
}

#[test]
fn a_call_of_a_later_function_passes_its_captures() {
    check(
        "let f c =\n\
         \x20 let rec a n = if n = 0 then c else b (n - 1)\n\
         \x20 and b n = if n = 0 then c + 1 else a (n - 1) in\n\
         \x20 a 3\n\
         let () = print_int (f 5)\n",
        "6",
    );
}

#[test]
fn captures_cross_a_cycle_of_three_functions() {
    // Only the last function names `x` and `y`; `a` has no variable of its own.
    check(
        "let f x y =\n\
         \x20 let rec a n = b (n - 1)\n\
         \x20 and b n = if n < 0 then 0 else c (n - 1)\n\
         \x20 and c n = if n < 1 then x * 10 + y else a n in\n\
         \x20 a 5\n\
         let () = print_int (f 4 2)\n",
        "42",
    );
}

#[test]
fn captures_pass_through_inner_closures_and_function_values() {
    check(
        "let f c l =\n\
         \x20 let rec a n = List.map (fun x -> if n = 0 then x else b (n - 1) x) l\n\
         \x20 and b n x = match a n with y :: _ -> x + y + c | [] -> c in\n\
         \x20 List.iter print_int (a 1); List.iter print_int (List.map (b 0) l)\n\
         let () = f 3 [1; 2]\n",
        "5656",
    );
}

#[test]
fn a_parameter_hides_a_function_of_the_group() {
    check(
        "let f c =\n\
         \x20 let rec a b = b + c\n\
         \x20 and b n = a n * c in\n\
         \x20 b 2\n\
         let () = print_int (f 3)\n",
        "15",
    );
}

#[test]
fn functions_without_captures_call_one_another() {
    check(
        "let f n =\n\
         \x20 let rec even n = n = 0 || odd (n - 1)\n\
         \x20 and odd n = n <> 0 && even (n - 1) in\n\
         \x20 if even n then 1 else 0\n\
         let () = print_int (f 10); print_int (f 7)\n",
        "10",
    );
}

#[test]
fn a_function_may_apply_itself_to_some_of_its_arguments() {
    check(
        "let f d = let rec aux i u = if i >= d then u else let g = aux (i + 1) in g (u + i) in aux 0\n\
         let () = print_int (f 4 10)\n",
        "16",
    );
    check(
        "let f d n =\n\
         \x20 let rec aux k i = if i >= n then [] else (i * k + d) :: List.concat_map (aux (k + 1)) [i + 1]\n\
         \x20 in aux 1 0\n\
         let () = List.iter print_int (f 1 3)\n",
        "137",
    );
}

#[test]
fn functions_that_are_values_are_in_both_passes() {
    check(
        "let twice x = x * 2\n\
         let f d n =\n\
         \x20 let rec one n = if n = 0 then [d] else List.map twice (two (n - 1))\n\
         \x20 and two n = if n = 0 then [d + 1] else List.map twice (one (n - 1)) in one n\n\
         let g d n = let rec go n = if n = 0 then [d] else List.map twice (go (n - 1)) in go n\n\
         let () = List.iter print_int (f 1 3 @ g 3 2 @ List.map twice [1])\n",
        "16122",
    );
}

#[test]
fn list_sort_runs() {
    check(
        "let () = List.iter print_int (List.sort (fun a b -> a - b) [5; 3; 8; 1; 9; 2; 7])\n",
        "1235789",
    );
}
