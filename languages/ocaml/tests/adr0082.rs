//! ADR 0082: OCaml tuple-element `as` patterns, base-prefixed/suffixed ints, and recursive values.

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
fn adr0082_i1_tuple_elem_as_and_trailing_tuple_as() {
    run_ocaml(
        r#"let () =
  let a = match (10, 20) with (x as y, z) -> x + y + z in
  let b = match (1, 2) with (_a, _b as t) -> fst t + snd t in
  let c = match (3, 4, 5) with (p as p2, q as q2, r) -> p + p2 + q + q2 + r in
  Printf.printf "%d,%d,%d\n" a b c"#,
        "40,3,19\n",
    );
}

#[test]
fn adr0082_i2_camlworks_dream_as_tuple_patterns_parse() {
    let src = r#"type elem = { element_name : [ `HTML | `SVG ] * string }
type res = Fail of int * string * string
let f x =
  match x with
  | ({ element_name = `HTML, n } as e, _, _) -> (e, n)
let g y =
  match y with
  | ((ns, name') as name, attrs) -> (name, ns, name', attrs)
let h z =
  match z with
  | Fail (0 as consumed, _, _) -> consumed
  | _ -> -1
"#;
    let src_owned = src.to_owned();
    let res = std::thread::Builder::new()
        .stack_size(128 * 1024 * 1024)
        .spawn(move || (FRONTEND.dump_cst)(&src_owned))
        .expect("spawn parse")
        .join()
        .expect("join parse");
    assert!(res.is_ok(), "expected parse success, got: {res:?}");
}

#[test]
fn adr0082_i3_base_prefixed_and_suffixed_int_literals() {
    run_ocaml(
        r#"let () =
  let sum = 0xff + 0X10 + 0o10 + 0O7 + 0b101 + 0B11 in
  let c64 = 0x5555_5555_5555_5555L in
  let c32 = 0xffff_ffffl in
  let n = 0x10n in
  Printf.printf "%d,%s,%s,%s\n"
    sum
    (Int64.to_string c64)
    (Int32.to_string c32)
    (Nativeint.to_string n)"#,
        "294,6148914691236517205,-1,16\n",
    );
}

#[test]
fn adr0082_i4_recursive_value_bindings_let_rec() {
    run_ocaml(
        r#"type node = { next : node; prev : node }
let () =
  let rec seq = { next = seq; prev = seq } in
  let rec a = 1 :: b and b = 2 :: a in
  Printf.printf "%b,%b,%d\n"
    (seq.next == seq)
    (seq.prev == seq)
    (List.hd a + List.hd (List.tl a))"#,
        "true,true,3\n",
    );
}

#[test]
fn adr0082_i5_mixed_fn_and_val_let_rec_and_and_bindings() {
    run_ocaml(
        r#"let () =
  let rec v = Some f and f x = x + 1 in
  let g x = x * 2 and y = 21 in
  let r1 = match v with Some h -> h 41 | None -> 0 in
  Printf.printf "%d,%d\n" r1 (g y)"#,
        "42,42\n",
    );
}
