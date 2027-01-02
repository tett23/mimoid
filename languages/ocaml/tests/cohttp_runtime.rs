//! Regression tests for `caml_hash`, `caml_string_hash`, polymorphic `Hashtbl`, and
//! `mirage/ocaml-cohttp` pure `Http` runtime initialization and response checks.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn assert_output(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn string_hash_and_seeded_hash_match_ocaml() {
    assert_output(
        r#"
let () =
  Printf.printf "%d|%d|%d|%d|%d|%d|%d\n"
    (String.hash "")
    (String.hash "a")
    (String.hash "abcd")
    (String.hash "abcde")
    (String.hash "abcdef")
    (String.hash "abcdefg")
    (String.seeded_hash 17 "abc")
"#,
        "0|721651713|65890154|335633756|926323203|577950338|315195392\n",
    );
}

#[test]
fn hashtbl_hash_primitives_and_bounds_match_ocaml() {
    assert_output(
        r#"
let () =
  Printf.printf "%d|%d|%d|%d|%d|%d|%d|%d|%d|%d|%d|%d\n"
    (Hashtbl.hash 0)
    (Hashtbl.hash 42)
    (Hashtbl.hash (-1))
    (Hashtbl.hash "")
    (Hashtbl.hash "content-length")
    (Hashtbl.seeded_hash 17 "abc")
    (Hashtbl.hash_param 0 100 "abc")
    (Hashtbl.hash 0.0)
    (Hashtbl.hash (-0.0))
    (Hashtbl.hash 1.5)
    (Hashtbl.hash nan)
    (Hashtbl.hash true);
  Printf.printf "%b|%b|%b\n"
    (Hashtbl.hash "content-length" = String.hash "content-length")
    (Hashtbl.hash (Bytes.of_string "abc") = Hashtbl.hash "abc")
    (Hashtbl.hash false = Hashtbl.hash 0 && Hashtbl.hash () = Hashtbl.hash 0)
"#,
        "129913994|395478795|911466517|0|384731574|315195392|0|256347020|256347020|819188451|841516429|883721435\ntrue|true|true\n",
    );
}

#[test]
fn hashtbl_hash_compound_and_cyclic_values() {
    assert_output(
        r#"
type box = { left : int; right : string }
type tree = Leaf | Node of int * tree * tree

let rec ones = 1 :: ones

let () =
  let h1 = Hashtbl.hash (1, "a", [2; 3], Some 4, { left = 5; right = "ok" }) in
  let h2 = Hashtbl.hash (1, "a", [2; 3], Some 4, { left = 5; right = "ok" }) in
  let h_none = Hashtbl.hash None in
  let h_leaf = Hashtbl.hash Leaf in
  let h_node1 = Hashtbl.hash (Node (1, Leaf, Leaf)) in
  let h_node2 = Hashtbl.hash (Node (1, Leaf, Leaf)) in
  let h_arr = Hashtbl.hash [| 10; 20; 30 |] in
  let h_arr_same = Hashtbl.hash [| 10; 20; 30 |] in
  let h_ref = Hashtbl.hash (ref 99) in
  let h_cyc = Hashtbl.hash ones in
  let h_fn = Hashtbl.hash (fun x -> x + 1) in
  let lz = lazy (10 + 20) in
  let _ = Lazy.force lz in
  let h_lz = Hashtbl.hash lz in
  let h_unforced = Hashtbl.hash (lazy (1 + 2)) in
  Printf.printf "%b|%b|%b|%b|%b|%b|%b|%b|%b\n"
    (h1 = h2)
    (h_node1 = h_node2)
    (h_arr = h_arr_same)
    (h_none >= 0 && h_leaf >= 0)
    (h_ref >= 0 && h_lz >= 0 && h_unforced >= 0)
    (h_cyc >= 0)
    (h_fn >= 0)
    (Hashtbl.hash [1; 2; 3] <> Hashtbl.hash [1; 2; 4])
    (Hashtbl.hash 0x1_0000_0000 <> Hashtbl.hash 0)
"#,
        "true|true|true|true|true|true|true|true|true\n",
    );
}

#[test]
fn polymorphic_hashtbl_and_cohttp_header_pattern() {
    assert_output(
        r#"
let is_header_with_list_value =
  let headers_with_list_values =
    [|
      "accept";
      "accept-encoding";
      "cache-control";
      "connection";
      "content-encoding";
      "transfer-encoding";
      "vary";
    |]
  in
  let tbl = Hashtbl.create (Array.length headers_with_list_values) in
  headers_with_list_values |> Array.iter (fun h -> Hashtbl.add tbl h ());
  fun h -> Hashtbl.mem tbl h

let () =
  let tbl = Hashtbl.create 4 in
  for i = 0 to 30 do
    Hashtbl.add tbl ("k" ^ string_of_int i) i
  done;
  Hashtbl.replace tbl "k5" 500;
  Hashtbl.remove tbl "k3";
  Printf.printf "%b|%b|%b|%d|%s|%s|%d\n"
    (is_header_with_list_value "transfer-encoding")
    (is_header_with_list_value "content-length")
    (Hashtbl.mem tbl "k3")
    (Hashtbl.find tbl "k5")
    (match Hashtbl.find_opt tbl "k3" with None -> "none" | Some _ -> "some")
    (match Hashtbl.find_opt tbl "k29" with None -> "none" | Some v -> string_of_int v)
    (Hashtbl.length tbl)
"#,
        "true|false|false|500|none|29|30\n",
    );
}
