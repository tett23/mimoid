//! ADR 0375: specialize a private Format.ksprintf forwarder at its direct calls.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn compile(source: &str, signature: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(
        &FRONTEND,
        &[
            SourceText::utf8("main.ml", source),
            SourceText::utf8("main.mli", signature),
        ],
    )
}

#[test]
fn adr0375_i1_a1_direct_calls() {
    let source = r#"
let forward fmt = Format.ksprintf (fun s -> "[" ^ s ^ "]") fmt
let digits = format_of_string "%d"
let () =
  print_endline (forward "");
  print_endline (forward digits 42);
  print_endline (forward "%d" 43)
"#;
    assert_e2e_wasm_and_native(&compile(source, "").unwrap(), "[]\n[42]\n[43]\n");
}

#[test]
fn adr0375_i2_a1_preserves_lexical_scope_and_effect_order() {
    let source = r#"
let prefix = "original:"
let forward fmt =
  Format.ksprintf
    (let () = print_endline "continuation" in
     fun s -> print_endline (prefix ^ s)) fmt
let prefix = "shadow:"
let () =
  forward "%d:%d"
    (let () = print_endline "first argument" in 42)
    (let () = print_endline "second argument" in 43);
  let forward s = print_endline s in
  forward prefix
"#;
    assert_e2e_wasm_and_native(
        &compile(source, "").unwrap(),
        "second argument\nfirst argument\ncontinuation\noriginal:42:43\nshadow:\n",
    );
}

#[test]
fn adr0375_i3_a1_rejects_dynamic_exported_and_indirect() {
    let definition = "let forward fmt = Format.ksprintf print_endline fmt\n";
    for (tail, signature) in [
        ("let use fmt = forward fmt\n", "val use : string -> unit\n"),
        (
            "let () = forward \"\"\n",
            "val forward : (unit, Format.formatter, unit) format -> unit\n",
        ),
        ("let alias = forward\nlet () = alias \"\"\n", ""),
    ] {
        let err = compile(&format!("{definition}{tail}"), signature).unwrap_err();
        assert!(
            err.contains("unsupported dynamic format string in `Format.ksprintf`"),
            "{err}"
        );
    }
}

#[test]
fn adr0375_i2_a1_resolves_parameter_and_format_module() {
    let shadowed_parameter = r#"
let forward fmt = Format.ksprintf (fun s -> let fmt = "prefix:" in fmt ^ s) fmt
let () = print_endline (forward "%d" 42)
"#;
    assert_e2e_wasm_and_native(&compile(shadowed_parameter, "").unwrap(), "prefix:42\n");
    let shadowed_module = r#"
module Format = struct
  let ksprintf k s = k ("custom:" ^ s)
end
let forward fmt = Format.ksprintf print_endline fmt
let () = forward "%d"
"#;
    assert_e2e_wasm_and_native(&compile(shadowed_module, "").unwrap(), "custom:%d\n");
}

#[test]
fn adr0375_i3_a1_requires_explicit_non_export() {
    let source = r#"
let forward fmt = Format.ksprintf print_endline fmt
let () = forward "literal"
"#;
    let err = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap_err();
    assert!(
        err.contains("unsupported dynamic format string in `Format.ksprintf`"),
        "{err}"
    );
}
