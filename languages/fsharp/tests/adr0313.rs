//! ADR 0313: the escapes of the literals and the formats of F#. The expected outputs are those of
//! .NET SDK 8.0.428, where `Errors.fs` is `let message (e: exn) = e.Message`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_stops_after, assert_e2e_wasm_and_native};
use std::path::Path;

const ERRORS: &str = "module Errors\nlet message (e: exn) = e.Message\n";

fn compile(main: &str) -> Result<Vec<FrontendCoreModule>, String> {
    let files = [
        (Path::new("Main.fs"), main),
        (Path::new("Errors.fs"), ERRORS),
    ];
    compile_program(&FRONTEND, &files)
}

fn program(statement: &str) -> String {
    format!("module Main\n\n[<EntryPoint>]\nlet main _ =\n  {statement}\n  0\n")
}

/// `65533` is the replacement character that takes the place of half of a surrogate pair.
#[test]
fn adr0313_i1_literals_match_the_compiler() {
    let characters = [
        (r"'\u00e9'", "233"),
        (r"'\b'", "8"),
        (r"'\a'", "7"),
        (r"'\f'", "12"),
        (r"'\v'", "11"),
        (r"'\065'", "65"),
        (r"'\x41'", "65"),
        (r"'\ud800'", "55296"),
        (r"'\U00000041'", "65"),
    ];
    let strings = [
        (r#""\U0001F600" = "\ud83d\ude00""#, "true"),
        (r#""\ud800\ud800x\udc00" = "\ufffd\ufffdx\ufffd""#, "true"),
        (r#""\999" = "\231""#, "true"),
        (r#""\12".Length = 3"#, "true"),
        (r#""\q".Length = 2"#, "true"),
        ("\"a\\\n         b\" = \"ab\"", "true"),
        (r#"@"\n" = "\\n""#, "true"),
        (r#""""\u00e9""".Length = 6"#, "true"),
    ];
    let lines = characters
        .iter()
        .map(|(literal, _)| format!("printfn \"%d\" (int {literal})"))
        .chain(
            strings
                .iter()
                .map(|(test, _)| format!("printfn \"%b\" ({test})")),
        );
    let lines: Vec<String> = lines.collect();
    let expected = characters.iter().chain(&strings);
    let expected: String = expected.map(|(_, text)| format!("{text}\n")).collect();
    let modules = compile(&program(&lines.join("\n  "))).expect("compile F#");
    assert_e2e_wasm_and_native(&modules, &expected);
}

#[test]
fn adr0313_i2_invalid_escapes_and_formats_are_rejected() {
    for (literal, escape) in [
        (r"'\q'", r"\q"),
        (r"'\999'", r"\999"),
        (r"'\U0001F600'", r"\U"),
        (r#""\U00110000""#, r"\U"),
    ] {
        let error = compile(&program(&format!("ignore {literal}"))).expect_err(literal);
        let expected = format!("Main.fs:5:10: invalid escape `{escape}`");
        assert!(error.starts_with(&expected), "{error}");
    }
    for (call, why) in [
        (r#"printfn "%z" 3"#, "invalid format `%z`"),
        (r#"printfn "%05s" "ab""#, "invalid format `%05s`"),
        (r#"printfn "%.2d" 3"#, "invalid format `%.2d`"),
        (r#"printfn "%+c" 'a'"#, "invalid format `%+c`"),
        (r#"printfn "%+ d" 3"#, "invalid format `%+ `"),
        (r#"printfn "%--5d" 3"#, "invalid format `%--`"),
        (r#"printfn "%#x" 3"#, "invalid format `%#`"),
        (r#"printfn "%5." 3.0"#, "invalid format `%5.`"),
        (r#"printfn "%1$d" 3"#, "invalid format `%1$`"),
        (r#"printfn "% A" 3"#, "invalid format `% A`"),
        (r#"printfn "100%""#, "invalid format `%`"),
        (r#"printfn "%a" 3 4"#, "unsupported format `%a`"),
        (r#"printfn "%t" 3"#, "unsupported format `%t`"),
        (r#"printfn "%M" 3.0"#, "unsupported format `%M`"),
        (
            r#"printfn "%d" 3I"#,
            "unsupported `%d` of the type `bigint`",
        ),
        (
            r#"printfn "%x" 1.5"#,
            "unsupported `%x` of the type `float`",
        ),
        (
            r#"printfn "%d" 1 2"#,
            "a format has more arguments than conversions",
        ),
    ] {
        let error = compile(&program(call)).expect_err(call);
        assert_eq!(error, format!("Main.fs:5:3: {why}"), "{call}");
    }
}

#[test]
fn adr0313_i3_formats_match_the_compiler() {
    let modules = compile(include_str!("adr0313_formats.fs")).expect("compile F#");
    assert_e2e_wasm_and_native(&modules, include_str!("adr0313_formats.txt"));
}

/// The bits of a negative number need the width of its type.
#[test]
fn adr0313_i3_a_negative_number_of_an_unknown_type_stops() {
    let main = "module Main

let unknown f = f f

[<EntryPoint>]
let main _ =
  printfn \"%x\" (unknown (fun _ -> 255))
  printfn \"%x\" (unknown (fun _ -> -1))
  0
";
    let modules = compile(main).expect("compile F#");
    let expected = "ff\nMain.fs:8:3: cannot determine the type for `%x`\n";
    assert_e2e_stops_after(&modules, expected);
}

#[test]
fn adr0313_i4_unknown_escapes_are_kept_only_where_the_language_keeps_them() {
    let modules = compile(&program(r#"printfn "%s" "\q\d""#)).expect("compile F#");
    assert_e2e_wasm_and_native(&modules, "\\q\\d\n");
}
