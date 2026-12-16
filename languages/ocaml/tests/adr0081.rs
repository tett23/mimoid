//! ADR 0081: OCaml `Sys` constants and `Bigarray` primitives.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn run_ocaml(src: &str, expected: &str) {
    let src_owned = src.to_owned();
    let mods = std::thread::Builder::new()
        .stack_size(128 * 1024 * 1024)
        .spawn(move || compile_program(&FRONTEND, &[SourceText::utf8("main.ml", src_owned)]))
        .expect("spawn compile")
        .join()
        .expect("join compile")
        .expect("compile_program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0081_i1_sys_constants_and_opaque_identity() {
    run_ocaml(
        r#"let () =
  let b = match Sys.backend_type with Sys.Native -> "Native" | Sys.Bytecode -> "Bytecode" | Sys.Other s -> s in
  Printf.printf "%b,%d,%d,%s,%b,%b,%b,%s,%s,%d,%b,%d\n"
    Sys.big_endian
    Sys.word_size
    Sys.int_size
    Sys.os_type
    Sys.unix
    Sys.win32
    Sys.cygwin
    b
    Sys.ocaml_version
    (Sys.opaque_identity 42)
    !Sys.interactive
    (Array.length Sys.argv)"#,
        "false,64,64,Unix,true,false,false,Native,5.5.2,42,false,1\n",
    );
}

#[test]
fn adr0081_i2_bigarray_create_dims_kind_and_layout() {
    run_ocaml(
        r#"let () =
  let a1 = Bigarray.Array1.create Bigarray.int Bigarray.c_layout 4 in
  let a2 = Bigarray.Array2.create Bigarray.float64 Bigarray.fortran_layout 2 3 in
  let a3 = Bigarray.Array3.create Bigarray.char Bigarray.c_layout 2 3 4 in
  let k = match Bigarray.Array1.kind a1 with Bigarray.Int -> "int" | _ -> "other" in
  let l1 = match Bigarray.Array1.layout a1 with Bigarray.C_layout -> "C" | Bigarray.Fortran_layout -> "F" in
  let l2 = match Bigarray.Array2.layout a2 with Bigarray.C_layout -> "C" | Bigarray.Fortran_layout -> "F" in
  let ga = Bigarray.Genarray.create Bigarray.int32 Bigarray.c_layout [| 5; 6 |] in
  Printf.printf "%d,%d,%d,%d,%d,%d,%s,%s,%s,%d,%d,%d\n"
    (Bigarray.Array1.dim a1)
    (Bigarray.Array2.dim1 a2)
    (Bigarray.Array2.dim2 a2)
    (Bigarray.Array3.dim1 a3)
    (Bigarray.Array3.dim2 a3)
    (Bigarray.Array3.dim3 a3)
    k
    l1
    l2
    (Bigarray.Genarray.num_dims ga)
    (Bigarray.Genarray.nth_dim ga 0)
    (Bigarray.Genarray.nth_dim ga 1)"#,
        "4,2,3,2,3,4,int,C,F,2,5,6\n",
    );
}

#[test]
fn adr0081_i3_bigarray_c_and_fortran_indexing_and_bounds() {
    run_ocaml(
        r#"let () =
  let c2 = Bigarray.Array2.create Bigarray.int Bigarray.c_layout 2 3 in
  Bigarray.Array2.set c2 0 2 17;
  c2.{1, 0} <- 29;
  let f2 = Bigarray.Array2.create Bigarray.int Bigarray.fortran_layout 2 3 in
  Bigarray.Array2.set f2 1 1 11;
  Bigarray.Array2.set f2 2 3 99;
  let oob =
    try
      ignore (Bigarray.Array2.get f2 0 1);
      "ok"
    with Invalid_argument _ -> "oob"
  in
  let u = Bigarray.Array2.unsafe_get c2 1 0 in
  Bigarray.Array3.set (Bigarray.Array3.create Bigarray.int Bigarray.c_layout 2 2 2) 1 1 1 7;
  Printf.printf "%d,%d,%d,%d,%d,%s\n"
    (Bigarray.Array2.get c2 0 2)
    c2.{1, 0}
    (Bigarray.Array2.get f2 1 1)
    (Bigarray.Array2.get f2 2 3)
    u
    oob"#,
        "17,29,11,99,29,oob\n",
    );
}

#[test]
fn adr0081_i4_bigarray_sub_and_slice_share_backing_storage() {
    run_ocaml(
        r#"let () =
  let a = Bigarray.Array1.create Bigarray.int Bigarray.c_layout 6 in
  Bigarray.Array1.fill a 0;
  let s = Bigarray.Array1.sub a 2 3 in
  Bigarray.Array1.set s 1 77;
  let m = Bigarray.Array2.create Bigarray.int Bigarray.c_layout 2 3 in
  Bigarray.Array2.fill m 0;
  let row = Bigarray.Array2.slice_left m 1 in
  Bigarray.Array1.set row 2 55;
  Printf.printf "%d,%d\n" (Bigarray.Array1.get a 3) (Bigarray.Array2.get m 1 2)"#,
        "77,55\n",
    );
}

#[test]
fn adr0081_i5_caml_bigstring_fixed_width_le_with_sub_and_bounds() {
    run_ocaml(
        r#"external get16 : (char, Bigarray.int8_unsigned_elt, Bigarray.c_layout) Bigarray.Array1.t -> int -> int = "%caml_bigstring_get16"
external set16 : (char, Bigarray.int8_unsigned_elt, Bigarray.c_layout) Bigarray.Array1.t -> int -> int -> unit = "%caml_bigstring_set16"
external get32 : (char, Bigarray.int8_unsigned_elt, Bigarray.c_layout) Bigarray.Array1.t -> int -> int32 = "%caml_bigstring_get32"
external set32 : (char, Bigarray.int8_unsigned_elt, Bigarray.c_layout) Bigarray.Array1.t -> int -> int32 -> unit = "%caml_bigstring_set32"
external get64 : (char, Bigarray.int8_unsigned_elt, Bigarray.c_layout) Bigarray.Array1.t -> int -> int64 = "%caml_bigstring_get64"
external set64 : (char, Bigarray.int8_unsigned_elt, Bigarray.c_layout) Bigarray.Array1.t -> int -> int64 -> unit = "%caml_bigstring_set64"
external get16u : (char, Bigarray.int8_unsigned_elt, Bigarray.c_layout) Bigarray.Array1.t -> int -> int = "%caml_bigstring_get16u"

let () =
  let base = Bigarray.Array1.create Bigarray.char Bigarray.c_layout 16 in
  Bigarray.Array1.fill base '\000';
  let sub = Bigarray.Array1.sub base 4 8 in
  set16 sub 0 4660;
  set32 sub 2 (Int32.of_int 287454020);
  let v64_in = Int64.add (Int64.shift_left (Int64.of_int 16909060) 32) (Int64.of_int 84281096) in
  set64 sub 0 v64_in;
  let b0 = Char.code (Bigarray.Array1.get base 4) in
  let b1 = Char.code (Bigarray.Array1.get base 5) in
  let g16 = get16u sub 0 in
  set32 sub 0 (Int32.of_int 1985229328);
  let g32 = get32 sub 0 in
  set64 sub 0 v64_in;
  let g64 = get64 sub 0 in
  let oob =
    try ignore (get16 sub 7); "ok" with Invalid_argument _ -> "oob"
  in
  Printf.printf "%d,%d,%d,%s,%b,%s\n"
    b0 b1 g16 (Int32.to_string g32) (Int64.equal g64 v64_in) oob"#,
        "8,7,1800,1985229328,true,oob\n",
    );
}

#[test]
fn adr0081_i6_bigarray_blit_fill_change_layout_and_reshape() {
    run_ocaml(
        r#"let () =
  let src = Bigarray.Array1.create Bigarray.int Bigarray.c_layout 4 in
  Bigarray.Array1.fill src 5;
  Bigarray.Array1.set src 1 9;
  let dst = Bigarray.Array1.create Bigarray.int Bigarray.c_layout 4 in
  Bigarray.Array1.blit src dst;
  let f = Bigarray.Array1.change_layout dst Bigarray.fortran_layout in
  let ga = Bigarray.genarray_of_array1 src in
  let r = Bigarray.reshape_2 ga 2 2 in
  Printf.printf "%d,%d,%d,%d\n"
    (Bigarray.Array1.get dst 1)
    (Bigarray.Array1.get f 2)
    (Bigarray.Array2.get r 0 1)
    (Bigarray.Array2.get r 1 0)"#,
        "9,9,9,5\n",
    );
}
