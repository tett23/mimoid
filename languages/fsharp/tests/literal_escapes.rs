//! The escapes in the character and string literals mean what they mean in F# (checked with `dotnet fsi` 8.0.428).

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Program.fs"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(source).expect("compile"), expected);
}

#[test]
fn escapes_are_decoded() {
    assert_prints(
        r#"module Program

[<EntryPoint>]
let main argv =
    printfn "%s" "\065\x42\u00e9\U0001F600\t\"\\\d|"
    printfn "%s" "a\ud800\
        b"
    printfn "%d" (int '\b')
    printfn "%d" (int '\065')
    printfn "%d" (int '\a')
    0
"#,
        "AB\u{e9}\u{1F600}\t\"\\\\d|\na\u{FFFD}b\n8\n65\n7\n",
    );
}

#[test]
fn an_unknown_escape_of_a_character_is_an_error() {
    let source = "module Program\n\n[<EntryPoint>]\nlet main argv =\n    int '\\q'\n";
    let err = compile(source).expect_err("unknown escape");
    assert!(err.contains("5:9: invalid escape `\\q`"), "{err}");
}
