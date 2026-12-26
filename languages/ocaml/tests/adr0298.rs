//! ADR 0298: the lazy values of OCaml.
//!
//! The expected outputs are those of `ocamlopt` 5.5.2.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, assert_wasip1_fails, outputs_wasm_and_native,
};
use mimoid_ocaml::lower::FRONTEND;

const PRELUDE: &str = r#"let p s = print_string s; print_char ' '
let n k = print_int k; print_char ' '
let b x = p (string_of_bool x)
let ev k = p "ev"; k
type cell = Cell of int * cell Lazy.t
"#;

fn try_compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    let source = format!("{PRELUDE}{source}");
    compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)])
}

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    try_compile(source).unwrap_or_else(|e| panic!("{e}\n{source}"))
}

/// The output of `source` after [`PRELUDE`].
fn assert_prints(source: &str, expected: &str) {
    assert_e2e_without_and_with_optimization(&compile(source), expected);
}

#[test]
fn adr0298_i1_unused_values_are_not_evaluated() {
    assert_prints(
        r#"
let _top = lazy (ev 1)
let () = let _x = lazy (ev 1) in p "unused"
let () = let m = Lazy.map (fun x -> x + 1) (lazy (ev 1)) in p "map"; n (Lazy.force m)
let rec from k = Cell (k, lazy (from (k + 1)))
let rec nth (Cell (x, r)) k = if k = 0 then x else nth (Lazy.force r) (k - 1)
let () = n (nth (from 0) 5)
let compared f = try b (f ()) with Invalid_argument m -> p m
let () = let x = lazy (ev 1) and y = lazy (ev 1) in
  compared (fun () -> x = y); compared (fun () -> compare x y = 0);
  ignore (Lazy.force x); ignore (Lazy.force y);
  compared (fun () -> x = y); compared (fun () -> compare x y = 0); compared (fun () -> x < lazy 2)
let () = let x = lazy (ev 1) in compared (fun () -> compare x x = 0)
"#,
        "unused map ev 2 5 compare: functional value compare: functional value ev ev \
         true true true true ",
    );
}

#[test]
fn adr0298_i2_values_are_evaluated_once() {
    assert_prints(
        r#"
let top = lazy (ev 3)
let () = let x = lazy (ev 2) in n (Lazy.force x + Lazy.force x)
let () = p "main"; n (Lazy.force top); n (Lazy.force top)
let () = let x = Lazy.from_fun (fun () -> ev 6) in n (Lazy.force x + Lazy.force_val x); b (Lazy.is_val x)
let () = let x = lazy (ev 5) in b (Lazy.is_val x); ignore (Lazy.force x); b (Lazy.is_val x)
let () = let k = 7 in b (Lazy.is_val (lazy k)); b (Lazy.is_val (lazy (fun x -> x + k)));
  b (Lazy.is_val (lazy 3)); b (Lazy.is_val (lazy (ev 1))); b (Lazy.is_val (Lazy.from_val 3))
let f = function (lazy 0, _) -> "zero" | (lazy k, lazy m) when k = m -> "same" | (lazy k, _) -> string_of_int k
let () = p (f (lazy (ev 0), lazy (ev 9))); p (f (lazy (ev 1), lazy (ev 1))); p (f (lazy (ev 1), lazy (ev 2)))
let () = let lazy x = lazy (ev 8) in n x
"#,
        "ev 4 main ev 3 3 ev 12 true false ev true true true true false true \
         ev zero ev ev same ev ev 1 ev 8 ",
    );
}

#[test]
fn adr0298_i3_errors_are_raised_where_the_value_is_used() {
    assert_prints(
        r#"
let x = lazy (p "ev"; failwith "b")
let get () = try Lazy.force x with Failure m -> p m; 0
let () = p "main"; n (get () + get ()); b (Lazy.is_val x)
"#,
        "main ev b b 0 false ",
    );
}

#[test]
fn adr0298_i4_nested_values_are_forced_one_by_one() {
    assert_prints(
        r#"
let () = let x = lazy (lazy (ev 4)) in let y = Lazy.force x in p "outer"; n (Lazy.force y)
"#,
        "outer ev 4 ",
    );
}

#[test]
fn adr0298_i5_a_value_that_needs_itself_stops_the_program() {
    let message = "ocaml: a lazy value needs its own value (CamlinternalLazy.Undefined)";
    for source in [
        "let rec x = lazy (Lazy.force x + 1)\nlet () = p \"a\"; n (Lazy.force x)\n",
        "let () = let rec x = lazy (Lazy.force x + 1) in p \"a\"; n (Lazy.force x)\n",
        "let () = let rec x = lazy (Lazy.force y) and y = lazy (Lazy.force x + 1) in\n\
         p \"a\"; n (Lazy.force x)\n",
    ] {
        let mods = compile(source);
        // The host of the tests for Wasm32 does not show the message.
        let [wasm, native] = outputs_wasm_and_native(&mods);
        for run in [&wasm, &native] {
            assert_eq!(String::from_utf8_lossy(&run.stdout), "a ", "{source}");
            assert!(!run.status.success(), "{source}");
        }
        assert_eq!(native.status.code(), Some(70), "{source}");
        let stderr = String::from_utf8_lossy(&native.stderr);
        assert_eq!(stderr, format!("{message}\n"), "{source}");
        assert_wasip1_fails(&mods, message);
    }
}

/// The values of a `let rec` may need one another inside `lazy`.
#[test]
fn adr0298_i5_values_that_contain_themselves() {
    assert_prints(
        r#"
let rec take k (Cell (x, r)) = if k > 0 then (print_int x; take (k - 1) (Lazy.force r))
let rec ones = lazy (Cell (1, ones))
let () = take 3 (Lazy.force ones); p ""
let rec a = Cell (1, lazy (print_string "."; c)) and c = Cell (2, lazy a)
let () = take 5 a; p ""
let () = let rec x = (lazy (snd x + 1), 5) in n (Lazy.force (fst x))
let () = let rec f k = if k = 0 then Lazy.force x else f (k - 1) and x = lazy (ev 7) in n (f 3 + f 2)
let () = let rec x = let y = print_string "k"; 3 in lazy (y + if true then 1 else Lazy.force x) in n (Lazy.force x)
let () = let rec x = let (k, m) = (3, 4) in lazy (if true then k + m else Lazy.force x) in n (Lazy.force x)
let () = let rec l = let v = lazy (Cell (3, l)) in print_string "v"; v in take 2 (Lazy.force l); p ""
let rec c = lazy (0 + d) and d = 42
let () = n (Lazy.force c)
let () = let y = 1 in
  let rec g = (let y = 2 in lazy (y + if true then 1 else Lazy.force h)) and h = lazy (y * 10 + Lazy.force g) in
  n (y + Lazy.force h)
"#,
        "111 1.2121 6 ev 14 k4 7 v33 42 14 ",
    );
}

#[test]
fn adr0298_i6_unknown_lazy_forms_are_errors() {
    for (source, expected) in [
        (
            "let f () = lazy `A\n",
            "unsupported polymorphic variant ``A`",
        ),
        (
            "let f x = match x with lazy [|1|] -> 1 | _ -> 2\n",
            "unsupported array pattern `[|1|]`",
        ),
    ] {
        let got = try_compile(source).expect_err(source);
        assert!(got.contains("main.ml:6:"), "{source}: {got}");
        assert!(got.contains(expected), "{source}: {got}");
    }
}

#[test]
fn adr0298_a3_a_sequence_of_a_million_values() {
    assert_prints(
        r#"
let rec from k = Cell (k, lazy (from (k + 1)))
let rec nth (Cell (x, r)) k = if k = 0 then x else nth (Lazy.force r) (k - 1)
let () = n (nth (from 0) 1000000)
let () = List.iter n (List.of_seq (Seq.take 3 (Seq.memoize (Seq.map ev (Seq.ints 0)))))
"#,
        "1000000 ev ev ev 0 1 2 ",
    );
}
