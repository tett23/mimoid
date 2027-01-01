//! Regression tests for live Docker OCaml 5.2.1 runs.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

#[test]
fn cyclic_let_rec_mutable_records_preserve_identity() {
    let source = r#"
type 'a seq = { mutable prev : 'a seq; mutable next : 'a seq }
type node = { mutable link : node; label : int }
type mixed = { mutable other : mixed; self_ref : mixed }

let create () =
  let rec s = { prev = s; next = s } in
  s

let top_seq =
  let rec s = { prev = s; next = s } in
  s

let () =
  let s = create () in
  let is_empty x = x.next == x && x.prev == x in
  print_endline (string_of_bool (is_empty s));
  print_endline (string_of_bool (is_empty top_seq));
  let rec a = { link = b; label = 1 } and b = { link = a; label = 2 } in
  print_endline (string_of_bool (a.link == b && b.link == a));
  let rec m = { other = m; self_ref = m } in
  print_endline (string_of_bool (m.other == m && m.self_ref == m))
"#;
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "true\ntrue\ntrue\ntrue\n");
}

#[test]
fn scanf_signed_integer_specifiers() {
    let source = r#"
let parse_range s =
  try
    let start, fini, total =
      Scanf.sscanf s "bytes %Ld-%Ld/%Ld" (fun a b c -> (a, b, c))
    in
    Printf.sprintf "%Ld:%Ld:%Ld" start fini total
  with
  | Scanf.Scan_failure _ -> "Scan_failure"
  | End_of_file -> "End_of_file"

let () =
  print_endline (parse_range "bytes 0-99/100");
  print_endline (parse_range "bytes -5-10/20");
  print_endline (parse_range "bytes +1_0-20/30");
  print_endline (parse_range "bytes -9223372036854775808-9223372036854775807/1");
  print_endline (parse_range "bytes 10-20/*");
  print_endline (parse_range "bytes -");
  print_endline (Scanf.sscanf "-42 +7" "%ld %nd" (fun a b -> Printf.sprintf "%ld:%nd" a b));
  print_endline (try Scanf.sscanf "x" "%Ld" (fun n -> Int64.to_string n) with Scanf.Scan_failure _ -> "Scan_failure")
"#;
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(
        &modules,
        concat!(
            "0:99:100\n",
            "-5:10:20\n",
            "10:20:30\n",
            "-9223372036854775808:9223372036854775807:1\n",
            "Scan_failure\n",
            "End_of_file\n",
            "-42:7\n",
            "Scan_failure\n",
        ),
    );
}

#[test]
fn float_literal_patterns() {
    let source = r#"
let classify x =
  match x with
  | 0. -> "zero"
  | -1.5 -> "neg"
  | +2.5 -> "pos"
  | 1.5 -> "one_half"
  | _ -> "other"

let () =
  print_endline (classify 0.);
  print_endline (classify (-0.));
  print_endline (classify (-1.5));
  print_endline (classify 2.5);
  print_endline (classify 1.5);
  print_endline (classify Float.nan);
  print_endline (match (lazy 1.5) with lazy 1.5 -> "lazy_ok" | _ -> "lazy_bad")
"#;
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "zero\nzero\nneg\npos\none_half\nother\nlazy_ok\n");
}
