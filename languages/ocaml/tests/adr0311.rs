//! ADR 0311: a constructor is its name and its number of arguments, and a record is its fields.
//!
//! `data/adr0311-types.ml` is written by `data/adr0311-types.py`, and its expected output is that
//! of `ocamlopt` 5.5.2. The outputs that `assert_prints` expects are those of `ocaml` 5.5.2.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_wasm_and_native, assert_e2e_without_and_with_optimization,
};
use mimoid_ocaml::lower::FRONTEND;

const PRELUDE: &str = r#"let p n = print_int n; print_char ' '
let b x = print_char (if x then 't' else 'f')
let sign n = print_char (if n < 0 then '<' else if n > 0 then '>' else '=')
"#;

fn try_compile(files: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(p, s)| SourceText::utf8(*p, *s))
        .collect();
    compile_program(&FRONTEND, &sources)
}

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    try_compile(&[("main.ml", source)]).unwrap_or_else(|e| panic!("{e}\n{source}"))
}

/// The output of `source` after [`PRELUDE`].
fn assert_prints(source: &str, expected: &str) {
    let mods = compile(&format!("{PRELUDE}{source}"));
    assert_e2e_without_and_with_optimization(&mods, expected);
}

/// `source` stops after `printed`, because the types do not agree on the order of `a` and `b`.
fn assert_stops(source: &str, printed: &str, a: &str, b: &str) {
    let expected = format!("{printed}the order of `{a}` and `{b}` differs between types\n");
    let mods = compile(&format!("{PRELUDE}{source}"));
    assert_e2e_stops_after(&mods, &expected);
}

fn assert_error(source: &str, expected: &str) {
    match try_compile(&[("main.ml", source)]) {
        Ok(_) => panic!("no error for {source}"),
        Err(e) => assert!(e.contains(expected), "{source}\n got {e}\nwant {expected}"),
    }
}

#[test]
fn adr0311_a1_programs_that_gave_a_wrong_result() {
    assert_prints(
        r#"
module A = struct type t = X | Y of int let tell = function X -> print_string "AX" | Y n -> p n end
type b = Z of int | X
let () = A.tell X
let v : A.t = X
let () = p (match v with X -> 1 | _ -> 9)
"#,
        "AX1 ",
    );
    assert_prints(
        r#"
type a = { x : int; y : int }
let (u : a) = { x = 1; y = 2 }
let (v : a) = { x = 1; y = 2 }
type b = { y : int; x : int }
let () = b (u = v); p u.x; p (match v with { x; y } -> x * 10 + y)
"#,
        "t1 12 ",
    );
    assert_prints(
        r#"
type t = P of (int * int)
let sub (P (x, y)) = x - y
type u = P of int * int
let () = p (sub (P (5, 1) : t)); p (match (P (7, 2) : u) with P (x, y) -> x - y)
"#,
        "4 5 ",
    );
    assert_stops(
        r"
type a = L | M | N
let sort (l : a list) = List.sort compare l
let () = p (List.length (sort [L; L; M]))
type b = N | M
let () = p (List.length (sort [N; M; L]))
",
        "3 ",
        "M",
        "N",
    );
}

#[test]
fn adr0311_a1_a_record_of_a_type_that_is_not_in_scope() {
    let q = "type t = { p : int; q : int }\nlet get v = v.q * 10 + v.p\n";
    let main = "let () = print_int (Q.get { q = 4; p = 3 })\n";
    let mods = try_compile(&[("main.ml", main), ("q.ml", q)]).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&mods, "43");
}

#[test]
fn adr0311_a2_every_pair_of_types() {
    let program = include_str!("data/adr0311-types.ml");
    let mut parts = program.split("\n\n");
    let head = parts.next().expect("the functions");
    let parts: Vec<&str> = parts.collect();
    let expected: Vec<&str> = include_str!("data/adr0311-types.out").lines().collect();
    assert_eq!(parts.len(), expected.len());
    for (parts, expected) in parts.chunks(128).zip(expected.chunks(128)) {
        let mods = compile(&format!("{head}\n{}\n", parts.join("\n")));
        assert_e2e_wasm_and_native(&mods, &format!("{}\n", expected.join("\n")));
    }
}

#[test]
fn adr0311_i1_one_name_in_many_types() {
    assert_prints(
        r#"
module A = struct type t = X | Y of int let f = function X -> 1 | Y n -> n end
module B = struct type t = Y of int | X let f = function X -> 2 | Y n -> n * 2 end
type c = X | Z | Y of int
let f = function X -> 3 | Z -> 0 | Y n -> n * 3
let () = p (A.f X); p (B.f X); p (f X); p (A.f (Y 5)); p (B.f (Y 5)); p (f (Y 5))
let () = p (A.f A.X); p (B.f B.(Y 7)); b (A.X = A.X); b (Z = X)
"#,
        "1 2 3 5 10 15 1 14 tf",
    );
    // The number of arguments.
    assert_prints(
        r#"
module N = struct type t = C let f C = 0 end
module O = struct type t = C of int let f (C x) = x end
module T = struct type t = C of int * int let f (C (x, y)) = x * 10 + y end
let () = p (N.f C); p (O.f (C 1)); p (T.f (C (1, 2)))
let () = p (match T.C (1, 2) with C _ -> 5); p (match O.C 1 with C _ -> 6)
"#,
        "0 1 12 5 6 ",
    );
}

#[test]
fn adr0311_i1_several_arguments_or_one_tuple() {
    assert_prints(
        r#"
module A = struct type t = P of int * int let f (P (x, y)) = x - y let g (P _) = 1 end
module B = struct type pair = int * int type t = P of pair let f (P (x, y)) = x - y end
let f = function A.P (x, y) -> x + y
let g = function B.P (x, y) -> x + y
let () = p (f (A.P (5, 1))); p (g (B.P (5, 1))); p (A.g (P (5, 1) : A.t))
let () = p (B.f (P (5, 1) : B.t)); let v : B.t = P (9, 1) in p (g v)
let (w : A.t) = P (8, 1)
let () = p (A.f w)
type 'a box = Q of 'a
type 'a two = R of 'a * 'a
let () = match Q (1, 2) with Q (x, y) -> p (x + y)
let () = match R (1, 2) with R (x, y) -> p (x + y)
type 'a res = Ok of 'a * int | Err of int
module T = struct type ('a, 'b) t = Ok of 'a * 'b end
let sum = function Ok (a, b) -> a + b | Err e -> e
let () = p (sum (Ok (1, 2) : int res)); p (sum (Ok (2, 2) : (int res)))
let () = match (Ok (3, 4) : (int, int) T.t) with T.Ok (a, b) -> p (a * b)
let () = match (Ok (3, 4) : (int * int, string) result) with Ok (a, b) -> p (a - b) | Error _ -> ()
"#,
        "6 6 1 4 10 7 3 3 3 4 12 -1 ",
    );
    // An `int` is no tuple.
    assert_prints(
        r#"
module A = struct type t = P of int let f (P x) = x end
type t = P of int * int
let () = p (A.f (P 3)); p (match P (5, 1) with P (x, y) -> x - y)
"#,
        "3 4 ",
    );
}

#[test]
fn adr0311_i1_exceptions_that_are_also_constructors() {
    assert_prints(
        r#"
type command = Exit | Run
open Stdlib
let e = Exit
let () = p (try raise e with Exit -> 1)
let name = function (Run : command) -> 1 | Exit -> 2
let () = p (name Exit); p (name Run)
"#,
        "1 2 1 ",
    );
    assert_prints(
        r#"
let e = Exit
module M = struct
  type command = Exit | Run
  let () = p (try raise e with Stdlib.Exit -> 1)
  let run = function Run -> 3 | Exit -> 4
end
let () = p (M.run M.Exit)
"#,
        "1 4 ",
    );
    assert_prints(
        r#"
module T = struct type t = Empty | Node of int end
let f : T.t -> int = function Empty -> 1 | Node n -> n
let () = p (f Empty); p (f (Node 5))
let () = p (try raise Queue.Empty with Queue.Empty -> 2)
open Queue
let () = p (try ignore (Queue.pop (Queue.create ())); 0 with Empty -> 3)
let () = p (try raise Empty with Stack.Empty -> 4 | Empty -> 5)
let () = p (f (Empty : T.t)); p (match (Empty : exn) with Empty -> 6 | _ -> 7)
"#,
        "1 5 2 3 5 1 6 ",
    );
}

#[test]
fn adr0311_i1_a_constructor_with_a_record() {
    assert_prints(
        r#"
module A = struct type t = C of { x : int; w : int } let f (C { x; _ }) = x end
module B = struct type r = { w : int; x : int } type t = C of r let f (C r) = r.x end
let () = p (A.f (C { x = 1; w = 2 })); p (B.f (C { x = 3; w = 4 }))
let () = p (match B.C { x = 5; w = 6 } with C { x; w } -> x * 10 + w)
let () = p (match A.C { x = 5; w = 6 } with C r -> r.w)
"#,
        "1 3 56 6 ",
    );
}

#[test]
fn adr0311_i1_one_set_of_fields_with_and_without_mutable() {
    assert_prints(
        r#"
module A = struct type t = { x : int; y : int } let f v = v.x * 10 + v.y end
module B = struct type t = { mutable y : int; x : int } let set v = v.y <- v.y + 5 end
let (a : A.t) = { x = 1; y = 2 }
let (c : B.t) = { x = 3; y = 4 }
let () = B.set c; p (A.f a); p c.y; p c.x; p (match c with { x; y } -> x + y)
let () = p (A.f { a with x = 7 }); b (a = { a with x = 1 }); b (c = { c with y = 0 })
type cell = { contents : int }
let () = p { contents = 5 }.contents; let r = ref 1 in r := 6; p !r; p r.contents
"#,
        "12 9 3 12 72 tf5 6 6 ",
    );
}

#[test]
fn adr0311_i1_the_fields_are_computed_in_the_order_written() {
    let source = "type t = { b : int; a : int }\nlet s v = print_int v; v\n\
                  let v = { b = s 1; a = s 2 }\nlet () = print_int (v.b * 10 + v.a)\n";
    assert_e2e_without_and_with_optimization(&compile(source), "1212");
}

#[test]
fn adr0311_i2_equality_does_not_depend_on_other_types() {
    assert_prints(
        r#"
type a = One | Two
let same (x : a) y = b (x = y); b (x <> y)
type c = Two | One
let () = same One One; same One Two; same Two Two; b ([One; Two] = [One; Two]); b (Two = Two)
"#,
        "tffttftt",
    );
    assert_stops(
        "type a = One | Two\ntype b = Two | One\nlet () = b (One = Two); b (One < Two)\n",
        "f",
        "One",
        "Two",
    );
}

#[test]
fn adr0311_i2_records_with_functions() {
    let types = "type a = { f : int -> int; n : int }\ntype c = { n : int; f : int -> int }\n\
                 let g x = x\nlet v n : a = { f = g; n }\n";
    assert_prints(
        r#"
type a = { f : int -> int; n : int }
type c = { n : int; f : int -> int }
let g x = x
let v n : a = { f = g; n }
let () = b (try v 1 = v 1 with Invalid_argument _ -> true)
"#,
        "t",
    );
    assert_stops(
        &format!("{types}let () = p 1; b (v 1 = v 2)\n"),
        "1 ",
        "f",
        "n",
    );
    // One order of the fields: that of the declaration, not of the names.
    assert_prints(
        r#"
type a = { z : int; f : int -> int }
type c = { f2 : int -> int; a2 : int }
let g x = x
let () = b ({ z = 1; f = g } = { z = 2; f = g })
let () = b (try { f2 = g; a2 = 1 } = { f2 = g; a2 = 2 } with Invalid_argument _ -> true)
"#,
        "ft",
    );
}

#[test]
fn adr0311_i3_records_are_compared_in_the_order_declared() {
    assert_prints(
        r#"
type t = { z : int; a : int }
let v z a = { z; a }
let () = sign (compare (v 1 2) (v 2 1)); sign (compare (v 2 1) (v 1 2)); b (v 1 9 < v 2 0)
"#,
        "<>t",
    );
    // Two types with other orders, and values with one field that differs.
    assert_prints(
        r#"
type t = { x : int; y : int }
type u = { y : int; x : int }
let v x y : t = { x; y }
let () = sign (compare (v 1 2) (v 1 3)); sign (compare (v 2 2) (v 1 2)); b (v 1 2 <= v 1 2)
let () = b (v 1 2 = v 2 1)
"#,
        "<>tf",
    );
    let types = "type t = { x : int; y : int }\ntype u = { y : int; x : int }\n\
                 let v x y : t = { x; y }\n";
    assert_stops(
        &format!("{types}let () = p 1; sign (compare (v 1 2) (v 2 1))\n"),
        "1 ",
        "x",
        "y",
    );
    assert_stops(
        &format!("{types}let () = p 1; b (v 1 2 < v 2 1)\n"),
        "1 ",
        "x",
        "y",
    );
}

#[test]
fn adr0311_i3_types_whose_orders_make_a_cycle() {
    assert_prints(
        r#"
type t1 = A | B
type t2 = B | C
type t3 = C | A
let () = b ((A : t1) < B); b ((B : t2) < C); b ((C : t3) < A)
let () = sign (compare (B : t1) A); sign (compare (C : t2) B); sign (compare (A : t3) C)
"#,
        "ttt>>>",
    );
}

#[test]
fn adr0311_i4_exceptions_of_two_declarations() {
    assert_prints(
        r#"
module A = struct exception E let f () = raise E end
module B = struct exception E let f () = raise E end
let test f = p (try f () with A.E -> 1 | B.E -> 2)
let () = test A.f; test B.f
exception E of int
let () = test (fun () -> try raise (E 1) with E n -> p n; raise A.E)
exception F
let f () = raise F
exception F
let () = p (try f () with F -> 1 | _ -> 2); p (try raise F with F -> 3)
let () = let exception F in p (try f () with F -> 4 | _ -> 5); p (try raise F with F -> 6)
let () = p (try raise F with F -> 7)
"#,
        "1 2 1 1 2 3 5 6 7 ",
    );
    assert_prints(
        r#"
type t = ..
type t += X of int | Y
module M = struct type t += X of int type u = Y | Z end
let f = function X n -> n | M.X n -> n * 10 | Y -> 3 | _ -> 4
let () = p (f (X 1)); p (f (M.X 1)); p (f (Y : t)); p (match M.Z with Y -> 5 | Z -> 6)
"#,
        "1 10 3 6 ",
    );
}

#[test]
fn adr0311_i5_forms_that_need_a_type() {
    assert_error(
        "type t = P of (int * int)\ntype u = P of int * int\nlet v =\n  P (5, 1)\n",
        "main.ml:4:3: constructor `P` may take 2 arguments or one tuple; write its type, as in \
         `(P (a, b) : t)`",
    );
    assert_error(
        "type t = Empty | Node\nopen Queue\nlet v = Empty\n",
        "main.ml:3:9: `Empty` is both an exception and a constructor; write its type, as in \
         `(Empty : exn)`",
    );
    // The tag of `command` is that of `Stdlib.Exit`, which is not the `Exit` in scope.
    assert_error(
        "type command = Exit | Run\nexception Exit\nlet f e = match e with Exit -> 1 | _ -> 2\n",
        "main.ml:3:24: `Exit` is both an exception and a constructor; write its type, as in \
         `(Exit : exn)`",
    );
    assert_error(
        "let v = Nowhere 1\n",
        "main.ml:1:9: unresolved name `Nowhere`",
    );
}

/// The names have the same hash. A script tried the names `C0`, `C1`, ... and `f0`, `f1`, ...
#[test]
fn adr0311_i5_two_names_with_one_tag() {
    assert_error(
        "type t = C29224 | C68740\n",
        "have the same tag; rename one",
    );
    assert_error(
        "type t = { f18034 : int }\ntype u = { f59150 : int }\n",
        "have the same tag; rename one",
    );
}
