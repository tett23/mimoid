//! Root ADR 0227: hexadecimal floating point literals have the value of OCaml 5.5.2.
//!
//! `adr0227_bits.txt` has the literals of the table for Koka (`languages/koka/tests/adr0227.rs`)
//! and 6 at the ends of the range. The bits are what OCaml 5.5.2 of nixpkgs prints for
//! `Printf.printf "%016Lx" (Int64.bits_of_float (<literal>))`.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::{FRONTEND, parse_ocaml_float_lit};
use std::path::Path;

#[test]
fn adr0227_i3_hex_floats_have_the_bits_of_ocaml() {
    let table = include_str!("adr0227_bits.txt");
    let mut wrong = Vec::new();
    for line in table.lines() {
        let (literal, bits) = line.split_once(' ').expect("literal and bits");
        let got = parse_ocaml_float_lit(literal).expect(literal);
        let got = format!("{:016x}", got.to_bits());
        if got != bits {
            wrong.push(format!("{literal}: {got}, want {bits}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(table.lines().count(), 213);
}

#[test]
fn adr0227_i3_programs_read_hex_floats() {
    let src = r#"let show b = print_endline (if b then "true" else "false")

let () =
  show (0x1.0p-1074 = 5e-324);
  show (0x1.0p-1074 > 0.0);
  show (0x0.00000000000001p1078 < 1.0 /. 0.0);
  show (0x1p99999999999 = 1.0 /. 0.0);
  show (0x1.8 = 1.5)
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("hex.ml"), src)]).expect("compile OCaml");
    assert_e2e_wasm_and_native(&mods, "true\ntrue\ntrue\ntrue\ntrue\n");
}
