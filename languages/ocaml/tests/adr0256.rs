//! ADR 0256: the formats of `Printf` and `Format`. The tables in `tests/data` hold the results
//! of OCaml 5.5.2 (`scripts/gen-ocaml-printf-vectors.ml`).

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_bytes, assert_e2e_wasm_and_native_traps,
};
use mimoid_ocaml::lower::FRONTEND;
use mimoid_ocaml::printf::accepts;
use std::fmt::Write;

const FORMATS: &str = include_str!("data/adr0256-formats.tsv");
const FLOATS: &str = include_str!("data/adr0256-floats.txt");

fn try_compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)])
}

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(128 * 1024 * 1024)
            .spawn_scoped(scope, || try_compile(source).expect("compile OCaml"))
            .expect("spawn compile")
            .join()
            .expect("join compile")
    })
}

fn assert_output(source: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(source), expected);
}

/// Each row is the arguments of `Printf.sprintf` and the result.
fn assert_strings(rows: &[(&str, &str)]) {
    let mut source = "open Printf\n".to_owned();
    let mut expected = String::new();
    for (args, result) in rows {
        writeln!(source, "let () = print_endline (sprintf {args})").unwrap();
        writeln!(expected, "{result}").unwrap();
    }
    assert_output(&source, &expected);
}

#[test]
fn adr0256_i1_literal_characters() {
    assert_strings(&[
        ("\"\"", ""),
        ("\"%%\"", "%"),
        ("\"%@\"", "@"),
        ("\"a%!b%,c@.@[d@]@@\"", "abc@.@[d@]@@"),
    ]);
}

#[test]
fn adr0256_i1_integers() {
    assert_strings(&[
        ("\"%5d|\" 42", "   42|"),
        ("\"%-5d|\" 42", "42   |"),
        ("\"%05d\" 42", "00042"),
        ("\"%+d\" 42", "+42"),
        ("\"% d\" 42", " 42"),
        ("\"%2d\" 42", "42"),
        ("\"%2d\" 123", "123"),
        ("\"%08d\" (-42)", "-0000042"),
        ("\"%.10d\" (-42)", "-0000000042"),
        ("\"%#08x\" 255", "0x0000ff"),
        ("\"%*d|\" (-5) 42", "42   |"),
        ("\"%#d\" 1234567", "1_234_567"),
        ("\"%x %X %o %ld\" 42 42 42 42l", "2a 2A 52 42"),
    ]);
}

#[test]
fn adr0256_i1_strings_and_characters() {
    assert_strings(&[
        (r#""%S" "a\"b""#, r#""a\"b""#),
        (r#""%C" '\n'"#, r"'\n'"),
        (r#""%-6s|" "a\"b""#, "a\"b   |"),
        (r#""%B %b" true false"#, "true false"),
        (r#""%t" (fun () -> "T")"#, "T"),
        (r#""%a" (fun () x -> x ^ "!") "A""#, "A!"),
    ]);
    let source = "let () = Printf.printf \"%c%c%s\" '\\200' 'a' (String.make 1 '\\201')\n";
    assert_e2e_wasm_and_native_bytes(&compile(source), b"\xc8a\xc9");
}

#[test]
fn adr0256_i1_floats() {
    assert_strings(&[
        ("\"%.3f|%g|%h\" 1.5 0.1 1.0", "1.500|0.1|0x1p+0"),
        ("\"%.0f %.0f %.0f\" 0.5 1.5 2.5", "0 2 2"),
        ("\"%f %f %f\" (-0.0) infinity nan", "-0.000000 inf nan"),
        ("\"%F %F\" 3. infinity", "3. infinity"),
        (
            "\"%e %h\" 5e-324 5e-324",
            "4.940656e-324 0x0.0000000000001p-1022",
        ),
    ]);
    assert_output(
        "let f x = Printf.sprintf \"%f\" x\n\
         external hex : float -> int -> char -> string = \"caml_hexstring_of_float\"\n\
         external format : string -> float -> string = \"caml_format_float\"\n\
         let () = print_endline (f 2.5); print_endline (string_of_float 0.1);\n\
         \x20 print_endline (string_of_float 1e22); print_endline (hex 1.5 (-1) '+');\n\
         \x20 print_endline (format \"%-7.2f\" 1.005 ^ \"|\" ^ format \"%+07.1e\" 12.5);\n\
         \x20 print_endline (try format \"%d\" 1. with Invalid_argument s -> s)\n",
        "2.500000\n0.1\n1e+22\n+0x1.8p+0\n1.00   |+1.2e+01\nformat_float\n",
    );
}

#[test]
fn adr0256_i1_format_newlines() {
    assert_output(
        "let () = Format.printf \"a@.b@\\nc@?d@@e@%%f%@g\"; \
         print_string (Format.sprintf \"%3d@.\" 1)\n",
        "a\nb\ncd@e%f@g  1\n",
    );
}

#[test]
fn adr0256_i1_output_functions_write_in_order() {
    assert_output(
        r#"
let pp oc x = output_string oc ("<" ^ x ^ ">")
let ppb b x = Buffer.add_string b ("(" ^ x ^ ")")
let ppf f x = Format.pp_print_string f ("{" ^ x ^ "}")
let () =
  Printf.printf "a%ab%tc\n" pp "x" (fun oc -> output_string oc "y");
  Printf.fprintf stdout "%a%d\n" pp "z" 3;
  let b = Buffer.create 8 in
  Printf.bprintf b "[%a%5d]" ppb "w" 7;
  print_endline (Buffer.contents b);
  Format.printf "%a-%s\n" ppf "p" "q";
  Format.fprintf Format.std_formatter "%d%a\n" 1 ppf "r";
  print_endline (Format.asprintf "%03d" 7)
"#,
        "a<x>byc\n<z>3\n[(w)    7]\n{p}-q\n1{r}\n007\n",
    );
}

#[test]
fn adr0256_i2_unsupported_formats_stop() {
    for (call, text, function) in [
        (
            "Printf.sprintf \"%(%d%)\" \"%d!\" 3",
            "%(%d%)",
            "Printf.sprintf",
        ),
        (
            "Printf.sprintf \"a%{%d%}\" \"%d\"",
            "%{%d%}",
            "Printf.sprintf",
        ),
        ("Printf.sprintf \"%_d\"", "%_d", "Printf.sprintf"),
        ("Format.sprintf \"@[%d@]\" 1", "@[", "Format.sprintf"),
        (
            "Format.asprintf \"%a\" Format.pp_print_int 1",
            "%a",
            "Format.asprintf",
        ),
    ] {
        let source = format!("let () = print_string (try {call} with _ -> \"caught\")\n");
        let message = format!("unsupported format `{text}` in `{function}`");
        assert_e2e_wasm_and_native_traps(&compile(&source), &message);
    }
    assert_output(
        "let f () = Format.printf \"@[%d@]\" 1\nlet g x = Printf.sprintf \"%(%d%)\" x 3\n\
         let () = print_endline \"ok\"\n",
        "ok\n",
    );
}

#[test]
fn adr0256_i3_invalid_formats_are_errors() {
    for (format, arg) in [
        ("%05s", "\"ab\""),
        ("%q", "1"),
        ("%5", ""),
        ("%+s", "\"\""),
        ("%.3s", "\"\""),
        ("%-08d", "1"),
        ("%5c", "'a'"),
        ("%(%q%)", ""),
        ("%(%d", ""),
        ("%[a", ""),
    ] {
        let source = format!("let () = print_string (Printf.sprintf \"{format}\" {arg})\n");
        let err = try_compile(&source).expect_err(format);
        let expected = format!("main.ml:1:39: invalid format `{format}`");
        assert!(err.contains(&expected), "{err}");
    }
    for format in ["%[^]a-z%%%]]", "%{%d%(%s%)%}", "%_5.3f", "%0c", "%n%l%L%N"] {
        assert!(accepts(format), "{format}");
    }
    for format in ["%[%a]", "%{%d%)", "%_+d", "%_.*f", "%0-5d", "%++d"] {
        assert!(!accepts(format), "{format}");
    }
}

#[test]
fn adr0256_i4_values_are_computed_once_in_order() {
    assert_output(
        r#"
let v s x = print_string s; x
let () =
  print_endline (String.concat "," (List.map (Printf.sprintf "%d") [1; 2]));
  let f = Printf.sprintf "%d-%s-%*d" (v "a" 1) in
  print_endline (f "x" 4 5);
  print_endline (f "y" 3 6);
  let p = Printf.printf "%s%d\n" (v "b" "z") in
  print_string "|";
  p 1;
  p 2;
  let q = Printf.fprintf stdout "%a%d\n" (fun oc s -> output_string oc s) in
  q "w" 3;
  let k = Printf.ksprintf (fun s x y -> s ^ x ^ y) "%d" (v "c" 1) (v "d" "e") (v "f" "g") in
  print_endline k;
  print_endline (Printf.ksprintf (fun s -> s ^ "!") "%d%d" 1 2);
  Printf.ifprintf stdout "%d%s" (v "h" 1) (v "i" "");
  Printf.ifprintf stdout "%d%s" 1 "";
  Printf.ikfprintf (fun oc -> output_string oc "\nk\n") stdout "%d" 1
"#,
        "1,2\na1-x-   5\n1-y-  6\nb|z1\nz2\nw3\ncdf1eg\n12!\nhi\nk\n",
    );
}

#[test]
fn adr0256_a2_combinations_of_flags_widths_and_precisions() {
    let mut source = String::new();
    let mut expected = String::new();
    let mut calls = 0;
    for line in FORMATS.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(accepts(fields[0]), fields.len() > 1, "{}", fields[0]);
        for call in fields[1..].chunks(2) {
            if calls % 50 == 0 {
                writeln!(source, "let () = print_string \"\"").unwrap();
            }
            calls += 1;
            let (format, args) = (fields[0], call[0]);
            writeln!(
                source,
                "  ; print_endline (Printf.sprintf \"{format}|\" {args})"
            )
            .unwrap();
            writeln!(expected, "{}|", call[1]).unwrap();
        }
    }
    assert_output(&source, &expected);
}

#[test]
fn adr0256_a3_random_floats() {
    let bits: String = FLOATS.lines().map(|l| &l[..16]).collect();
    let expected: String = FLOATS.lines().map(|l| format!("{}\n", &l[17..])).collect();
    let source = format!(
        r#"
let bits = "{bits}"
let digit c = if c >= 'a' then Char.code c - 87 else Char.code c - 48
let rec number i n acc =
  if n = 0 then acc
  else number (i + 1) (n - 1)
    (Int64.logor (Int64.shift_left acc 4) (Int64.of_int (digit bits.[i])))
let () =
  for i = 0 to String.length bits / 16 - 1 do
    let x = Int64.float_of_bits (number (i * 16) 16 0L) in
    Printf.printf "%.17g %.3f %e %h\n" x x x x
  done
"#
    );
    assert_output(&source, &expected);
}
