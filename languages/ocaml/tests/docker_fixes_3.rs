//! Regression tests for QCheck optional-parameter record callbacks and unannotated
//! first-class module arguments whose callee parameter supplies the package signature.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn assert_output(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn optional_param_stored_in_record_field_wraps_callee_with_optional_param() {
    assert_output(
        r#"
module Shrink = struct
  type 'a t = 'a -> 'a list

  let char c = if c = 'a' then [] else ['a']

  let char_upper c = if c = 'Z' then [] else ['Z']

  let bytes ?(shrink = char) b =
    let s = Bytes.to_string b in
    if String.length s = 0 then []
    else List.map (fun c -> Bytes.of_string (String.make 1 c)) (shrink s.[0])
end

type 'a arbitrary = {
  value : 'a;
  shrink : ('a Shrink.t) option;
}

let make ?shrink value = { value; shrink }

let run_shrink arb =
  match arb.shrink with
  | None -> "none"
  | Some f -> String.concat "," (List.map Bytes.to_string (f arb.value))

let () =
  let a1 = make ~shrink:Shrink.bytes (Bytes.of_string "x") in
  let a2 = make ~shrink:(Shrink.bytes ~shrink:Shrink.char_upper) (Bytes.of_string "x") in
  let a3 = make (Bytes.of_string "x") in
  print_endline (run_shrink a1);
  print_endline (run_shrink a2);
  print_endline (run_shrink a3)
"#,
        "a\nZ\nnone\n",
    );
}

#[test]
fn optional_param_record_callback_rejects_required_label_and_non_record_use() {
    let labelled = r#"
type 'a box = { fn_opt : ('a -> 'a) option }
let make ?fn_opt () = { fn_opt }
let bad ~x = x + 1
let _ = make ~fn_opt:bad ()
"#;
    let err = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", labelled)]).unwrap_err();
    assert!(err.contains("takes `~x`"), "{err}");

    let not_record = r#"
let with_opt ?(k = 1) x = x + k
let apply ?f x =
  match f with
  | None -> x
  | Some g -> g x
let _ = apply ~f:with_opt 5
"#;
    let err = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", not_record)]).unwrap_err();
    assert!(err.contains("has optional parameters"), "{err}");
}

#[test]
fn unannotated_module_pack_inherits_callee_parameter_signature() {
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

let number_towards (type a) (module Number : Number with type t = a) ~(destination : a) (x : a) : a Seq.t =
  fun () ->
    Seq.unfold
      (fun current_shrink ->
        if Number.equal current_shrink x then None
        else
          let half_diff =
            Number.sub (Number.div x (Number.of_int 2)) (Number.div current_shrink (Number.of_int 2))
          in
          if half_diff = Number.of_int 0 then Some (current_shrink, x)
          else Some (current_shrink, Number.add current_shrink half_diff))
      destination ()

let int_towards destination x =
  let module Int : Number with type t = int = struct
    include Int
    let of_int = Fun.id
  end in
  number_towards (module Int) ~destination x

let int32_towards destination x =
  number_towards (module Int32) ~destination x

let int32_reordered destination x =
  number_towards ~destination (module Int32) x

let int64_towards destination x =
  number_towards (module Int64) ~destination x

let float_towards destination x =
  number_towards (module Float) ~destination x |> Seq.take 3

let local_helper x =
  let go (type a) (module N : Number with type t = a) (v : a) = N.add v (N.of_int 1) in
  go (module Int64) x

let () =
  let print_ints xs =
    List.iter (fun n -> print_int n; print_char ' ') (List.of_seq xs);
    print_newline ()
  in
  print_ints (int_towards 0 10);
  print_ints (Seq.map Int32.to_int (int32_towards 0l 8l));
  print_ints (Seq.map Int32.to_int (int32_reordered 0l 8l));
  print_ints (Seq.map Int64.to_int (int64_towards 0L 6L));
  print_ints (Seq.map int_of_float (float_towards 0. 16.));
  print_int (Int64.to_int (local_helper 41L));
  print_newline ()
"#,
        "0 5 8 9 \n0 4 6 7 \n0 4 6 7 \n0 3 5 \n0 8 12 \n42\n",
    );
}

#[test]
fn standalone_unannotated_module_pack_is_still_rejected() {
    let source = r#"
let x = (module Int32)
"#;
    let err = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap_err();
    assert!(err.contains("unsupported declaration"), "{err}");
}
