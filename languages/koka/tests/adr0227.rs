//! Root ADR 0227: hexadecimal floating point literals have the value of Koka 3.2.9.
//!
//! `adr0227_bits.txt` has the 7 literals of the ADR and 200 random ones: 100 of 1 to 100 bits,
//! with results around the subnormal numbers, `2^-1000` to `2^-960` and `2^-900` to `2^900`, and
//! 100 whose digits make an integer near `2^63`, many of them with a subnormal result. The bits
//! are what Koka 3.2.9 of nixpkgs prints for `(<literal>).float64-to-bits.show`, in hexadecimal.

use mimoid_koka::lower::{FRONTEND, parse_hex_float};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0227_i2_hex_floats_have_the_bits_of_koka() {
    let table = include_str!("adr0227_bits.txt");
    let mut wrong = Vec::new();
    for line in table.lines() {
        let (literal, bits) = line.split_once(' ').expect("literal and bits");
        let got = parse_hex_float(literal).expect(literal);
        let got = format!("{:016x}", got.to_bits());
        if got != bits {
            wrong.push(format!("{literal}: {got}, want {bits}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(table.lines().count(), 207);
}

#[test]
fn adr0227_i2_programs_read_hex_floats() {
    let src = r#"import std/num/float64

fun main()
  println(flt-min == 2.2250738585072014e-308)
  println(flt-true-min == 5.0e-324)
  println(flt-true-min > 0.0)
  println(0x1.8 == 1.5)
  println(-0x1.0p-1074 < 0.0)
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("hex.kk"), src)]).expect("compile Koka");
    assert_e2e_wasm_and_native(&mods, "True\nTrue\nTrue\nTrue\nTrue\n");
}
