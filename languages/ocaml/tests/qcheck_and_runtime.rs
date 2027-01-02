//! Regression tests for capturing local `let module` / functor arguments,
//! `Format.formatter_of_buffer` / `Format.kfprintf`, and `caml_obj_tag`.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn assert_output(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn local_module_functor_hashtbl_make_captures_enclosing_binding() {
    assert_output(
        r#"
module Observable = struct
  type 'a t = {
    print : 'a -> string;
    eq : 'a -> 'a -> bool;
    hash : 'a -> int;
  }
end

let create_poly (type k) (k_obs : k Observable.t) (gen : unit -> string) =
  let module T = Hashtbl.Make(struct
    type t = k
    let equal = k_obs.Observable.eq
    let hash = k_obs.Observable.hash
  end) in
  let tbl = T.create 8 in
  let get x =
    try Some (T.find tbl x)
    with Not_found ->
      let v = gen () in
      T.add tbl x v;
      Some v
  in
  let print_all () =
    let b = Buffer.create 32 in
    let to_b = Format.formatter_of_buffer b in
    T.iter
      (fun key value ->
        Format.fprintf to_b "%s->%s;" (k_obs.Observable.print key) value)
      tbl;
    Format.pp_print_flush to_b ();
    Buffer.contents b
  in
  let count_entries () =
    T.fold (fun _ _ acc -> acc + 1) tbl 0
  in
  let copy_and_replace x v =
    let tbl' = T.copy tbl in
    T.replace tbl' x v;
    T.find tbl' x
  in
  (get, print_all, count_entries, copy_and_replace)

let () =
  let mod10_obs = Observable.{
    print = string_of_int;
    eq = (fun a b -> a mod 10 = b mod 10);
    hash = (fun a -> a mod 10);
  } in
  let len_obs = Observable.{
    print = (fun s -> s);
    eq = (fun a b -> String.length a = String.length b);
    hash = String.length;
  } in
  let n = ref 0 in
  let (g1, p1, c1, r1) = create_poly mod10_obs (fun () -> incr n; "v" ^ string_of_int !n) in
  let (g2, p2, c2, _) = create_poly len_obs (fun () -> incr n; "w" ^ string_of_int !n) in
  let a1 = Option.get (g1 12) in
  let b1 = Option.get (g1 22) in
  let a2 = Option.get (g2 "abc") in
  let b2 = Option.get (g2 "xyz") in
  let rep = r1 12 "updated" in
  Printf.printf "%s|%s|%d|%s|%s|%s|%d|%s|%s\n"
    a1 b1 (c1 ()) (p1 ()) a2 b2 (c2 ()) (p2 ()) rep
"#,
        "v1|v1|1|12->v1;|w2|w2|1|abc->w2;|updated\n",
    );
}

#[test]
fn local_module_struct_capture_and_shadowing() {
    assert_output(
        r#"
let compute x =
  let inc n = n + 1 in
  let module M = struct
    let y = inc x
    let x = 200
    let z = x + 1
    let add_outer w = y + w
  end in
  (M.y, M.z, M.add_outer 5)

let () =
  let (a, b, c) = compute 10 in
  let (d, e, f) = compute 30 in
  Printf.printf "%d,%d,%d|%d,%d,%d\n" a b c d e f
"#,
        "11,201,16|31,201,36\n",
    );
}

#[test]
fn caml_obj_tag_distinguishes_runtime_tags_and_uniform_arrays() {
    assert_output(
        r#"
external as_float_arr : 'a array -> float array = "%identity"
external as_obj_arr : 'a array -> Obj.t array = "%identity"

let fill_with_junk (a : _ array) i len : unit =
  if Obj.(tag (repr a) = double_array_tag) then
    Array.fill (as_float_arr a) i len 0.
  else
    Array.fill (as_obj_arr a) i len (Obj.repr ())

let () =
  let ti = Obj.tag (Obj.repr 42) = Obj.int_tag in
  let tf = Obj.tag (Obj.repr 3.14) = Obj.double_tag in
  let ts = Obj.tag (Obj.repr "hi") = Obj.string_tag in
  let tc = Obj.tag (Obj.repr (fun x -> x + 1)) = Obj.closure_tag in
  let tl = Obj.tag (Obj.repr (lazy (1 + 2))) = Obj.lazy_tag in
  let ai = Array.make 4 10 in
  let af = Array.make 4 1.5 in
  fill_with_junk ai 2 2;
  fill_with_junk af 2 2;
  ai.(0) <- 7;
  af.(0) <- 2.5;
  Printf.printf "%b,%b,%b,%b,%b|%d,%.1f,%b\n"
    ti tf ts tc tl ai.(0) af.(0)
    (Obj.tag (Obj.repr af) = Obj.double_array_tag)
"#,
        "true,true,true,true,true|7,2.5,false\n",
    );
}

#[test]
fn format_buffer_and_kfprintf_write_to_buffer() {
    assert_output(
        r#"
let () =
  let buf = Buffer.create 32 in
  let fmt = Format.formatter_of_buffer buf in
  Format.fprintf fmt "x=%d " 7;
  let res = Format.kfprintf (fun out -> Format.pp_print_flush out (); Buffer.contents buf) fmt "y=%s" "ok" in
  print_endline res
"#,
        "x=7 y=ok\n",
    );
}
