//! ADR 0330: a constructor that `C (a, b)` leaves open between two arguments and one tuple holds a
//! tuple.
//!
//! The expected outputs are those of `ocamlopt` 5.5.2.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, outputs_wasm_and_native,
};
use mimoid_ocaml::lower::FRONTEND;

const PRELUDE: &str = r#"let p n = print_int n; print_char ' '
let b x = print_char (if x then 't' else 'f')
"#;

fn compile(files: &[(&str, &str)]) -> Vec<FrontendCoreModule> {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(p, s)| SourceText::utf8(*p, *s))
        .collect();
    compile_program(&FRONTEND, &sources).unwrap_or_else(|e| panic!("{e}"))
}

/// The output of `source` after [`PRELUDE`].
fn assert_prints(source: &str, expected: &str) {
    let mods = compile(&[("main.ml", &format!("{PRELUDE}{source}"))]);
    assert_e2e_without_and_with_optimization(&mods, expected);
}

/// `source` ends with an uncaught exception after it writes `stdout` and `stderr`.
fn assert_raises(source: &str, stdout: &str, stderr: &str) {
    for run in outputs_wasm_and_native(&compile(&[("main.ml", source)])) {
        let ended = (
            String::from_utf8_lossy(&run.stdout).into_owned(),
            String::from_utf8_lossy(&run.stderr).into_owned(),
            run.status.code(),
        );
        assert_eq!(ended, (stdout.to_owned(), stderr.to_owned(), Some(2)));
    }
}

#[test]
fn adr0330_i1_the_constructor_of_the_library_and_that_of_the_program() {
    assert_prints(
        r#"
type 'a p_res = Ok of 'a * int | Err of int
let r = Result.map fst (Ok (1, 2))
let () = match r with Ok n -> p n | Error _ -> ()
let own = function Ok (a, b) -> a - b | Err e -> e
let () = p (own (Ok (7, 2))); p (own (Err 3))
let () = match (Ok (5, 1) : (int * int, unit) result) with Ok q -> p (fst q) | Error () -> ()
let () = match Ok (5, 1) with Err _ -> () | Ok _ -> p 9
"#,
        "1 5 3 5 9 ",
    );
}

#[test]
fn adr0330_i1_two_arguments_and_one_tuple() {
    assert_prints(
        r#"
type t = P of (int * int)
type u = P of int * int
let () = match P (5, 1) with P (x, y) -> p (x - y)
let f (P (x, y) : t) = x + y
let g (P (x, y)) = x * y
let h (P q : t) = fst q
let () = p (f (P (3, 4))); p (g (P (3, 4))); p (h (P (8, 1)))
let () = b (P (1, 2) = P (1, 2)); b (P (1, 2) = P (1, 3)); p (compare (P (1, 5)) (P (2, 0))); p (compare (P (2, 5) : t) (P (2, 0)))
let () = b ((P (1, 2) : t) = P (1, 2)); b (P (1, 2) < P (1, 3))
let pair = (6, 7)
let () = p (h (P pair))
"#,
        "4 7 12 8 tf-1 1 tt6 ",
    );
}

#[test]
fn adr0330_i1_the_constructor_of_the_library_has_two_arguments() {
    assert_prints(
        r#"
type 'a box = Cons of 'a | Nothing
let s = List.to_seq [1; 2; 3]
let () = Seq.iter p (Seq.map (fun x -> x * 2) s)
let () = match s () with Seq.Cons (x, rest) -> p x; p (Seq.length rest) | Seq.Nil -> ()
let unbox = function Cons x -> x | Nothing -> 0
let () = p (unbox (Cons 5)); p (match Cons (3, 4) with Cons (a, b) -> a * b | Nothing -> 0)
let rec up n () = Seq.Cons (n, up (n + 1))
let () = Seq.iter p (Seq.take 3 (up 4)); p (Seq.fold_left ( + ) 0 (Seq.append (Seq.take 3 (up 1)) (Seq.return 10)))
let () = p (List.length (List.of_seq (Seq.zip (up 0 |> Seq.take 4) (up 9)))); p (fst (Option.get (Seq.uncons (up 3))))
let () = List.iter p (List.of_seq (List.to_seq [3;1;2] |> Seq.sorted_merge compare (List.to_seq [2;5])))
"#,
        "2 4 6 1 2 5 12 4 5 6 16 4 3 2 3 1 2 5 ",
    );
}

#[test]
fn adr0330_i1_two_and_three_arguments_and_one_tuple() {
    assert_prints(
        r#"
type a = C of int * int
type b = C of int * int * int | D
type c = C of (int * int)
type 'a d = C of 'a | E
let () = match (C (1, 2) : a) with C (x, y) -> p (x + y)
let () = match (C (1, 2, 3) : b) with C (x, y, z) -> p (x + y + z) | D -> ()
let () = match (C (3, 2) : c) with C (x, y) -> p (x + y)
let () = match C (1, 2, 4) with C (x, y, z) -> p (x + y + z) | E -> ()
let () = match C 8 with C x -> p x | E -> ()
"#,
        "3 6 5 7 8 ",
    );
}

#[test]
fn adr0330_i1_modules_in_expressions_and_functors() {
    assert_prints(
        r#"
let () = let module M = struct type 'a t = Ok of 'a * int | Err let f = function Ok (a, b) -> a + b | Err -> 0 end in
  let open M in p (f (Ok (1, 2))); p (match Result.map fst (Stdlib.Ok (1, 2)) with Stdlib.Ok n -> n | _ -> 0)
module F (X : sig type t = Some of int * int val v : t end) = struct let r = match X.v with X.Some (a, b) -> a - b end
module R = F (struct type t = Some of int * int let v = Some (9, 1) end)
let () = p R.r; p (match Some (3, 4) with Some (a, b) -> a * b | None -> 0)
let () = p (match List.find_opt (fun (a, _) -> a = 1) [1, 2] with Some (a, b) -> a + b | None -> 0)
"#,
        "3 1 8 12 3 ",
    );
}

#[test]
fn adr0330_i1_exceptions_that_share_the_constructor() {
    let source = r#"
exception X of int * int
type t = X of (int * int) | Y
type u = X of int * int
let f = function X (a, b) -> a + b
let () = try raise (X (4, 1)) with X (a, b) -> p (a - b)
let () = p (f (X (4, 1))); p (match (X (5, 5) : t) with X q -> fst q | Y -> 0)
let () = match (X (3, 1) : exn) with X (a, b) -> p (a * b) | _ -> p 0
let () = raise (X (2, 3))
"#;
    let source = format!("{PRELUDE}{source}");
    let stderr = "Fatal error: exception Main.X(2, 3)\n";
    assert_raises(&source, "3 5 5 3 ", stderr);
    let source = r#"
exception X of int * string * bool * int * int
type 'a t = X of 'a
let () = print_string "a"; raise (X (2, "q", true, 4, 5))
"#;
    let stderr = "Fatal error: exception Main.X(2, \"q\", 1, 4, 5)\n";
    assert_raises(source, "a", stderr);
}

#[test]
fn adr0330_i1_types_of_two_files() {
    let a = "type t = P of int * int\nlet make x y = P (x, y)\nlet sub (P (x, y)) = x - y\n";
    let main = "type u = P of (int * int)\nlet sum (P q) = fst q + snd q\n\
                let () = print_int (A.sub (P (7, 2)))\nlet () = print_int (sum (P (3, 1)))\n\
                let () = match A.make 4 2 with A.P (x, y) -> print_int (x * y)\n";
    let mods = compile(&[("a.ml", a), ("main.ml", main)]);
    assert_e2e_without_and_with_optimization(&mods, "548");
}

#[test]
fn adr0330_i2_other_constructors_keep_their_arguments() {
    let ctors = |source: &str| -> Vec<(String, usize)> {
        let mods = compile(&[("main.ml", source)]);
        let all = mods.iter().flat_map(|m| &m.ctors);
        all.filter(|c| c.name.starts_with("P_"))
            .map(|c| (c.name.clone(), c.arity))
            .collect()
    };
    let two = "type t = P of int * int\nlet v = P (1, 2)\n";
    assert_eq!(ctors(two), [("P_2".to_owned(), 2)]);
    // An `int` is no tuple.
    let int = format!("{two}type u = P of int\n");
    assert_eq!(ctors(&int), [("P_1".to_owned(), 1), ("P_2".to_owned(), 2)]);
    let open = format!("{two}type 'a u = P of 'a\n");
    assert_eq!(ctors(&open), [("P_1".to_owned(), 1)]);
}
