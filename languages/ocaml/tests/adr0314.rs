//! ADR 0314: the arguments of a call go to the parameters with their labels.
//!
//! `data/adr0314-orders.ml` is written by `data/adr0314-orders.py`, and its expected output is
//! that of `ocamlopt` 5.5.2. The other expected outputs are those of `ocaml` 5.5.2, except where a
//! test says that it checks the order of evaluation.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_ocaml::lower::FRONTEND;

const PRELUDE: &str = r#"let g ~a ~b = a - b
let f ?(x = 1) y = x * 10 + y
let p n = print_int n; print_char ' '
let show s v = print_string s; v
"#;

fn try_compile(files: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(p, s)| SourceText::utf8(*p, *s))
        .collect();
    compile_program(&FRONTEND, &sources)
}

fn assert_files_print(files: &[(&str, &str)], expected: &str) {
    let mods = try_compile(files).unwrap_or_else(|e| panic!("{e}\n{files:?}"));
    assert_e2e_without_and_with_optimization(&mods, expected);
}

/// The output of `source` after [`PRELUDE`].
fn assert_prints(source: &str, expected: &str) {
    assert_files_print(&[("main.ml", &format!("{PRELUDE}{source}"))], expected);
}

fn assert_errors(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        match try_compile(&[("main.ml", source)]) {
            Ok(_) => panic!("no error for {source}"),
            Err(e) => assert!(e.contains(expected), "{source}\n got {e}\nwant {expected}"),
        }
    }
}

#[test]
fn adr0314_i1_complete_record_uses_the_selected_field_shape() {
    let source = r#"
type writer = { data : int -> output; port : int }
and output = named:int -> int -> int
type other = { data : int; count : int }
let chosen = { data = (fun v ~named n -> v + named + n); port = 42 }
let () = print_int chosen.port
"#;
    assert_files_print(&[("main.ml", source)], "42");
}

#[test]
fn adr0314_i1_paired_interface_contributes_labels_without_defining_externals() {
    let files = [
        (
            "main.ml",
            "let () = print_int (Api.id (Api.diff ~b:2 ~a:44))",
        ),
        (
            "api.ml",
            r#"external id : int -> int = "%identity"
let diff ~a ~b = a - b"#,
        ),
        (
            "api.mli",
            r#"external id : int -> int = "%identity"
val diff : a:int -> b:int -> int"#,
        ),
    ];
    let modules = try_compile(&files).unwrap();
    assert_eq!(
        modules
            .iter()
            .flat_map(|module| &module.funcs)
            .filter(|func| func.name == "Api__id")
            .count(),
        1,
    );
    assert_e2e_without_and_with_optimization(&modules, "42");
}

#[test]
fn adr0314_a1_calls_with_labels() {
    assert_prints(
        r#"
let f2 ?x y = match x with None -> 10 + y | Some v -> v * 10 + y
let () = p (g ~b:1 ~a:5); p (g 5 1); p ((g ~b:1) ~a:5); p (f 3); p (f2 ~x:2 3)
let () = List.iter p (List.map (fun y -> f y) [1; 2])
let () = p (ListLabels.fold_left [1; 2; 3] ~init:10 ~f:(fun a x -> a - x))
let () = print_string (StringLabels.sub "abcdef" ~len:2 ~pos:3)
module Use (X : sig val g : b:int -> a:int -> int end) = struct
  let () = p (X.g ~a:5 ~b:1)
end
module U = Use (struct let g ~b ~a = a - b end)
let () = let a = 5 and b = 1 in p (g ~b ~a); p (g ~a:(a : int) ~b:1); p (g ~(b : int) ~a)
"#,
        "4 4 4 13 23 11 12 4 de4 4 4 4 ",
    );
}

#[test]
fn adr0314_a2_every_order() {
    assert_files_print(
        &[("main.ml", include_str!("data/adr0314-orders.ml"))],
        include_str!("data/adr0314-orders.out"),
    );
}

#[test]
fn adr0314_i1_where_the_labels_come_from() {
    assert_prints(
        r#"
let h = g
let k : b:int -> a:int -> int = fun ~b ~a -> a - b
type minus = b:int -> a:int -> int
let m : minus = k
type r = { sub : a:int -> b:int -> int; n : int }
let r = { sub = g; n = 3 }
module M = struct
  let g ~c ~d = c * d - c
  module N = struct let g ~x ~y = x - y end
end
external identity : 'a -> 'a = "%identity"
let () =
  p (h ~b:1 ~a:5); p (k ~a:5 ~b:1); p (m ~a:5 ~b:1); p (r.sub ~b:1 ~a:5);
  p (M.g ~d:4 ~c:2); p (M.N.g ~y:4 ~x:2);
  p ((fun ~a ~b -> a - b) ~b:1 ~a:5);
  p ((if r.n = 3 then g else fun ~a ~b -> a * b) ~b:1 ~a:5);
  p ((let z = 2 in fun ~a ~b -> (a - b) * z) ~b:1 ~a:5);
  p ((g : a:int -> b:int -> int) ~b:1 ~a:5);
  p (M.(g ~d:4 ~c:2))
let use (q : b:int -> a:int -> int) = q ~a:5 ~b:1
let use_field { sub; n } = sub ~b:1 ~a:n
let () = p (use k); p (use_field r); p (match r with { sub = s; _ } -> s ~b:1 ~a:7)
let rec down ~n ~by = if n < by then n else down ~by ~n:(n - by)
let () = p (down ~by:4 ~n:11)
let () = let rec even ~n ~k = if n = 0 then k else odd ~k ~n:(n - 1)
  and odd ~n ~k = if n = 0 then k + 1 else even ~k ~n:(n - 1) in
  p (even ~k:10 ~n:5)
"#,
        "4 4 4 4 6 -2 4 4 8 4 6 4 2 6 3 11 ",
    );
}

#[test]
fn adr0314_i1_an_interface_gives_the_labels() {
    let files = [
        (
            "main.ml",
            "let () = print_int (Geo.sub ~b:1 ~a:5); print_int (Geo.twice 5)\n",
        ),
        (
            "geo.mli",
            "val sub : a:int -> b:int -> int\nval twice : ?by:int -> int -> int\n",
        ),
        (
            "geo.ml",
            "let sub ~a ~b = a - b\nlet twice ?(by = 2) x = x * by\n",
        ),
    ];
    assert_files_print(&files, "410");
}

#[test]
fn adr0314_i1_functors_and_other_files() {
    let files = [
        (
            "main.ml",
            "open Lib\n\
             module R = Make (struct let k = 3 end)\n\
             let () = print_int (R.sub ~b:1 ~a:5); print_int (sub ~b:1 ~a:5)\n\
             let () = print_int (Lib.t.go ~y:1 ~x:5)\n",
        ),
        (
            "lib.ml",
            "type t = { go : x:int -> y:int -> int }\n\
             let sub ~a ~b = a - b\n\
             let t = { go = fun ~x ~y -> x * 10 + y }\n\
             module Make (K : sig val k : int end) = struct\n\
             \x20 let sub ~a ~b = (a - b) * K.k\n\
             end\n",
        ),
    ];
    assert_files_print(&files, "12451");
}

#[test]
fn adr0314_i2_optional_parameters() {
    assert_prints(
        r#"
let () = p (f 3); p (f ~x:2 3); p (f ?x:None 3); p (f 3 ~x:2); p (f ?x:(Some 4) 3)
let () = let x = 6 in p (f ~x 3); let x = Some 7 in p (f ?x 3)
let k ?a () = match a with None -> 0 | Some v -> v
let () = p (k ()); p ((k ~a:1) ())
let area ?(w = 2) ?(h = w + 1) () = w * 10 + h
let () = p (area ()); p (area ~w:5 ()); p (area ~h:5 ())
let y = 9
let outer ?(x = y) y = x * 10 + y
let () = p (outer 1)
let pair ?p:((a, b) = (1, 2)) c = a * 100 + b * 10 + c
let () = p (pair 3); p (pair ~p:(4, 5) 6)
let () = let inner ?(z = show "default " 8) y = z + y in p (inner ~z:1 1); p (inner 1)
let anon = fun ?(q = 5) r -> q - r
let () = p (anon 1); p (anon ~q:1 1)
"#,
        "13 23 13 23 43 63 73 0 1 23 56 25 91 123 456 2 default 9 4 0 ",
    );
}

#[test]
fn adr0314_i2_the_default_is_computed_once_and_only_when_needed() {
    assert_prints(
        r#"
let count = ref 0
let d () = incr count; 4
let f3 ?(x = d ()) y = x + x + y
let () = p (f3 1); p !count; p (f3 ~x:1 1); p !count
"#,
        "9 1 3 1 ",
    );
}

#[test]
fn adr0314_i3_some_of_the_arguments() {
    assert_prints(
        r#"
let three ~a ~b ~c = a * 100 + b * 10 + c
let () =
  let left = three ~b:2 in
  p (left ~a:1 ~c:3); p (left ~c:5 ~a:4); p ((left ~c:6) ~a:7);
  let mixed = f in p (mixed ~x:3 1);
  let add ~a = fun ~b -> a - b in p (add ~b:1 ~a:5); p ((add ~a:9) ~b:2);
  let deep ~a = let twice = a * 2 in fun c ~b -> twice + b * c in p (deep ~a:1 ~b:3 4)
"#,
        "123 425 726 31 4 7 14 ",
    );
}

/// The arguments are computed once, in the order written: the order of `ocamlopt` is another one.
#[test]
fn adr0314_i3_the_order_of_evaluation() {
    assert_prints(
        r#"
let three ~a ~b ~c = a * 100 + b * 10 + c
let () = p (three ~c:(show "c" 3) ~a:(show "a" 1) ~b:(show "b" 2))
let left = three ~b:(show "b" 2)
let () = print_char '|'; p (left ~c:(show "c" 3) ~a:(show "a" 1)); p (left ~a:4 ~c:5)
let first = g ~a:(show "a" 7)
let () = print_char '|'; p (first ~b:1); p (first ~b:2)
let () = p (f ~x:(show "x" 1) (show "y" 2))
"#,
        "cab123 b|ca123 425 a|6 5 xy12 ",
    );
}

#[test]
fn adr0314_i3_pipes() {
    assert_prints(
        r#"
let h ?(x = 1) ~k y = x * 100 + k * 10 + y
let () = p (3 |> f); p (f @@ 3); p (3 |> f ~x:2); p (f ~x:2 @@ 3); p (3 |> h ~k:4)
let () = [3; 1; 2] |> ListLabels.map ~f:(fun x -> x * 2) |> ListLabels.iter ~f:p
let () = p (("abc", 1) |> fun (s, at) -> Char.code (StringLabels.get s at))
"#,
        "13 13 23 23 143 6 2 4 98 ",
    );
}

#[test]
fn adr0314_i4_unknown_labels() {
    assert_prints(
        r#"
let app h = h ~a:1 ~b:2
let () = p (app g); p (app (fun ~a ~b -> a * b))
let twice h = h ~a:1 ~b:2 + h ~a:3 ~b:4
let () = p (twice g)
let g2 ~f x = f x
let () = p (g2 ~f:(fun y -> y + 1) 3)
"#,
        "-1 2 -2 4 ",
    );
    let g = "let g ~a ~b = a - b\n";
    let with_g = |rest: &str| format!("{g}{rest}");
    let cases = [
        (
            "let app h = h ~a:1 ~b:2 + h ~b:2 ~a:1\n".to_owned(),
            // OCaml 5.5.2 reports the same argument.
            "main.ml:1:29: the labels of `h` are not known; write its type, as in \
             `(h : b:int -> int)`",
        ),
        (
            "let app x = let h = List.hd x in h ~a:1\n".to_owned(),
            "main.ml:1:36: the labels of `h` are not known; write its type, as in \
             `(h : a:int -> int)`",
        ),
        (
            with_g("let x = g ~c:1 ~a:5\n"),
            "main.ml:2:11: `g` has no parameter labeled `c`",
        ),
        (
            with_g("let x = g ?a:(Some 5) ~b:1\n"),
            "main.ml:2:11: parameter `a` of `g` is not optional; write `~a`",
        ),
        (
            "let g2 ~f x = f x\nlet h y = y\nlet x = g2 h 3\n".to_owned(),
            "main.ml:3:9: `g2` may return a function; write the labels of its arguments",
        ),
    ];
    for (source, expected) in &cases {
        assert_errors(&[(source, expected)]);
    }
}

#[test]
fn adr0314_i5_functions_with_labels_as_values() {
    assert_prints(
        r#"
let call (h : int -> int) = h 5
let () = p (call f)
let () = let h : int -> int = f in p (h 1)
type r = { go : int -> int }
let () = p ({ go = f }.go 2)
let same ~(f : a:int -> b:int -> int) = f ~b:1 ~a:5
let () = p (same ~f:g)
"#,
        "15 11 12 4 ",
    );
    assert_errors(&[
        (
            "let f ?(x = 1) y = x + y\nlet l = List.map f [1]\n",
            "main.ml:2:18: `f` has optional parameters; write `fun y -> f y`",
        ),
        (
            "let g ~a ~b = a - b\nlet l = ref g\n",
            "main.ml:2:13: the labels of `g` are lost here; write `fun x y -> g ~a:x ~b:y`",
        ),
        (
            "let l = [fun ~a b -> a - b]\n",
            "main.ml:1:10: the labels of this function are lost here",
        ),
        (
            "let app h = h ~a:1 ~b:2\nlet x = app (fun ~b ~a -> a - b)\n",
            "main.ml:2:13: this function takes `~b` where `~a` is expected",
        ),
        (
            "let g ~b = b\nlet use (h : a:int -> int) = h ~a:1\nlet x = use g\n",
            "main.ml:3:13: `g` takes `~b` where `~a` is expected",
        ),
    ]);
}

#[test]
fn adr0314_a3_the_labels_of_the_library() {
    assert_prints(
        r#"
module Names = MoreLabels.Map.Make (String)
open StdLabels
let () =
  let m = Names.add ~data:4 ~key:"four" Names.empty in
  Names.iter m ~f:(fun ~key ~data -> print_string key; p data);
  p (List.fold_left ~init:0 ~f:(+) [1; 2; 3]);
  p (Array.fold_right [| 1; 2 |] ~init:10 ~f:(fun x a -> a - x));
  print_string (String.concat [ "a"; "b" ] ~sep:"-");
  print_string (Bytes.to_string (Bytes.sub (Bytes.of_string "hello") ~len:2 ~pos:1))
"#,
        "four4 6 7 a-bel",
    );
}

#[test]
fn adr0314_i6_calls_without_labels_do_not_change() {
    let plain =
        "let f x y = x - y\nlet () = print_int (f 5 1); print_int (List.fold_left f 9 [1])\n";
    let labelled = "let f ~x ~y = x - y\nlet () = print_int (f ~x:5 ~y:1); print_int (List.fold_left (fun x y -> f ~x ~y) 9 [1])\n";
    assert_files_print(&[("main.ml", plain)], "48");
    assert_files_print(&[("main.ml", labelled)], "48");
}

#[test]
fn adr0314_i1_nested_interface_gives_labels() {
    let files = [
        (
            "main.ml",
            "let () = print_int (Geo.Arithmetic.sub ~b:1 ~a:5)\n",
        ),
        (
            "geo.ml",
            "module Arithmetic = struct let sub = fun ~a ~b -> a - b end\n",
        ),
        (
            "geo.mli",
            "module Arithmetic : sig val sub : a:int -> b:int -> int end\n",
        ),
    ];
    assert_files_print(&files, "4");
}

#[test]
fn adr0314_i1_record_fields_agree_on_call_shape_across_result_types() {
    let source = r#"
module Parser = struct
  type 'a t = Done of 'a
  type 'a partial = { committed : int; continue : int -> off:int -> 'a t }
end
module Exported = struct
  type 'a state = Done of 'a
  type 'a partial = { committed : int; continue : int -> off:int -> 'a state }
end
include Parser
include Exported
let run p = p.continue ~off:2 p.committed
let () =
  let p : int Exported.partial = { committed = 40; continue = (fun x ~off -> Exported.Done (x + off)) } in
  match run p with Exported.Done n -> print_int n
"#;
    let modules = mimoid_lang_common::cli::compile_program(
        &mimoid_ocaml::lower::FRONTEND,
        &[mimoid_lang_common::cli::SourceText::utf8("main.ml", source)],
    )
    .unwrap();
    mimoid_lang_common::harness::assert_e2e_wasm_and_native(&modules, "42");
}

#[test]
fn adr0314_i4_record_fields_with_different_parameter_labels_remain_ambiguous() {
    let source = r#"
type first = { continue : off:int -> int }
type second = { continue : len:int -> int }
let f p = p.continue ~off:3
"#;
    let error = mimoid_lang_common::cli::compile_program(
        &mimoid_ocaml::lower::FRONTEND,
        &[mimoid_lang_common::cli::SourceText::utf8("main.ml", source)],
    )
    .unwrap_err();
    assert!(
        error.contains("the labels of `p.continue` are not known"),
        "{error}"
    );
}
