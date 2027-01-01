//! Static input formats used by Dream's HTTP date parser (ADR 0376).

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

#[test]
fn adr0376_i1_i2_i3_a1_scans_http_dates() {
    let source = include_str!("fixtures/adr0376.ml");
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(
        &modules,
        concat!(
            "imf\tSun 6 Nov 1994 8 49 37\n",
            "rfc850\tSunday 6 Nov 94 8 49 37\n",
            "asctime\tSun 6 Nov 1994 8 49 37\n",
            "whitespace-width\tSun 6 Nov 1994 8 49 37\n",
            "width-reads-punctuation\tScan_failure\n",
            "gmt-mismatch\tScan_failure\n",
            "trailing-byte\tScan_failure\n",
            "truncated\tEnd_of_file\n",
            "range-empty\t[]\n",
            "string-empty\t[]\n",
            "callback-failure\tFailure\n",
            "unsigned-width-exact\t123\n",
            "unsigned-width-over\tScan_failure\n",
            "unsigned-negative\tScan_failure\n",
        ),
    );
}

#[test]
fn adr0376_i2_i3_a1_preserves_order_and_qualified_exception_identity() {
    let source = r#"
let calls = ref 0
let scan s =
  try Scanf.sscanf
    (let () = print_endline "source" in s)
    "%2u%!"
    (let () = print_endline "continuation" in
     fun value -> incr calls; value)
  with Scanf.Scan_failure reason ->
    if String.length reason > 0 then -1 else -2
module Fake = struct
  exception Scan_failure of string
  let sscanf s fmt k = k (s ^ fmt)
end
let () =
  print_int (scan "6");
  print_newline ();
  print_int (scan "6!");
  print_newline ();
  print_int !calls;
  print_newline ();
  print_endline (Fake.sscanf "user" "%d" (fun s -> s));
  try
    (try raise (Fake.Scan_failure "custom") with Scanf.Scan_failure _ -> print_endline "bad")
  with Fake.Scan_failure s -> print_endline s
"#;
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(
        &modules,
        "continuation\nsource\n6\ncontinuation\nsource\n-1\n1\nuser%d\ncustom\n",
    );
}

#[test]
fn adr0376_i1_rejects_unsupported_and_dynamic_formats() {
    for (source, diagnostic) in [
        (
            "let scan fmt = Scanf.sscanf \"12\" fmt (fun x -> x)",
            "unsupported dynamic format string in `Scanf.sscanf`",
        ),
        (
            "let result = Scanf.sscanf \"12\" \"%d\" (fun x -> x)",
            "unsupported format `%d` in `Scanf.sscanf`",
        ),
    ] {
        let result = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]);
        assert!(result.unwrap_err().contains(diagnostic));
    }
}
