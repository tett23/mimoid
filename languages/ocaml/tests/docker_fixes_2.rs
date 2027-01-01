//! Regression tests for OCaml Format box functions and first-class module parameter lookup.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn assert_output(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn format_box_and_break_functions_match_ocaml() {
    assert_output(
        r#"
let format_fields fmt a b c =
  let open Format in
  pp_open_vbox fmt 0;
  pp_print_string fmt a;
  pp_print_cut fmt ();
  pp_open_hbox fmt ();
  pp_print_string fmt b;
  pp_print_space fmt ();
  pp_print_string fmt c;
  pp_close_box fmt ();
  pp_print_break fmt 2 1;
  pp_open_box fmt 1;
  pp_open_hvbox fmt 0;
  pp_open_hovbox fmt 2;
  pp_print_string fmt "end";
  pp_close_box fmt ();
  pp_close_box fmt ();
  pp_close_box fmt ();
  pp_close_box fmt ()

let () =
  let fmt = Format.str_formatter in
  format_fields fmt "a" "b" "c";
  print_endline (Format.flush_str_formatter ());
  Format.open_box 0;
  Format.open_hbox ();
  Format.open_vbox 1;
  Format.open_hvbox 2;
  Format.open_hovbox 3;
  Format.pp_print_string Format.std_formatter "ok";
  Format.close_box ();
  Format.close_box ();
  Format.close_box ();
  Format.close_box ();
  Format.close_box ();
  print_newline ()
"#,
        "ab c  end\nok\n",
    );
}

#[test]
fn first_class_module_parameter_with_type_constraint_looks_up_fields() {
    assert_output(
        r#"
module type Number = sig
  type t
  val equal : t -> t -> bool
  val div : t -> t -> t
  val add : t -> t -> t
  val sub : t -> t -> t
  val of_int : int -> t
end

module IntNum = struct
  type t = int
  let equal = Int.equal
  let div = Int.div
  let add = Int.add
  let sub = Int.sub
  let of_int x = x
end

let number_towards (type a) (module Number : Number with type t = a) ~(destination : a) (x : a) : a Seq.t =
  fun () ->
    Seq.unfold (fun current_shrink ->
      if Number.equal current_shrink x
      then None
      else
        let half_diff =
          Number.sub (Number.div x (Number.of_int 2)) (Number.div current_shrink (Number.of_int 2))
        in
        if half_diff = Number.of_int 0
        then Some (current_shrink, x)
        else Some (current_shrink, Number.add current_shrink half_diff))
      destination ()

let () =
  let xs = List.of_seq (number_towards (module IntNum : Number with type t = int) ~destination:0 10) in
  List.iter (fun n -> print_int n; print_char ' ') xs;
  print_newline ()
"#,
        "0 5 8 9 \n",
    );
}

#[test]
fn first_class_module_parameter_shadowing_and_let_unpack() {
    assert_output(
        r#"
module type Ops = sig
  type t
  val apply : t -> t
end

module Inc = struct
  type t = int
  let apply x = x + 1
end

module Double = struct
  type t = int
  let apply x = x * 2
end

let run_param ?(base = 10) (module Ops : Ops with type t = int) =
  let outer = Ops.apply base in
  let inner =
    let module Ops = Double in
    Ops.apply base
  in
  outer + inner + Ops.apply 0

let run_let_unpack p =
  let (module Ops : Ops with type t = int) = p in
  Ops.apply 5

let () =
  print_int (run_param (module Inc : Ops with type t = int));
  print_newline ();
  print_int (run_let_unpack (module Double : Ops with type t = int));
  print_newline ()
"#,
        "32\n10\n",
    );
}

#[test]
fn printexc_to_string_formats_predef_and_user_exceptions_with_printers() {
    assert_output(
        r#"
exception Unit_err
exception Code_err of int
exception Msg_err of string
exception Flag_err of bool
exception Pair_err of int * string

module Nested = struct
  exception Boom of int
end

let () =
  Printexc.register_printer (function
    | Code_err 42 -> Some "custom(42)"
    | _ -> None);
  List.iter
    (fun e -> print_endline (Printexc.to_string e))
    [
      Unit_err;
      Code_err 7;
      Code_err 42;
      Msg_err "hi";
      Flag_err true;
      Pair_err (3, "x");
      Nested.Boom 9;
      Failure "boom";
      Invalid_argument "bad";
      Not_found;
      Out_of_memory;
      Stack_overflow;
      Assert_failure ("a.ml", 3, 4);
      Match_failure ("b.ml", 5, 2);
      Undefined_recursive_module ("c.ml", 1, 0);
    ]
"#,
        "Main.Unit_err\nMain.Code_err(7)\ncustom(42)\nMain.Msg_err(\"hi\")\nMain.Flag_err(1)\nMain.Pair_err(3, \"x\")\nMain.Nested.Boom(9)\nFailure(\"boom\")\nInvalid_argument(\"bad\")\nNot_found\nOut of memory\nStack overflow\nFile \"a.ml\", line 3, characters 4-10: Assertion failed\nFile \"b.ml\", line 5, characters 2-7: Pattern matching failed\nFile \"c.ml\", line 1, characters 0-6: Undefined recursive module\n",
    );
}
