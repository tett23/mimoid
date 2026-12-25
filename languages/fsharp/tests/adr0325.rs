//! ADR 0325: the order in which the top level of an F# file runs, its entry point, and what a name
//! stands for. The `.txt` files are what .NET SDK 8.0.428 prints for the programs of the same name.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, output_wasip1_start, outputs_wasm_and_native,
};
use std::path::Path;

const ONE: &str = r#"module One
let r = [| 0 |]
let k = 5
do printfn "init"
printfn "init again"
let f () = 7
let g () = r.[0] <- r.[0] + k; r.[0]
"#;

const TWO: &str = r#"module Two
printfn "two starts"
let (low, high) = (One.g (), One.g ())
printfn "two ends"
module Inner =
    printfn "two inner"
    let only () = 3
    let value = high + 1
"#;

const NEVER: &str = r#"module Never
printfn "never"
let size = 3
let twice x = 2 * x
"#;

const BAD: &str = r#"module Bad
printfn "bad starts"
let before = [| 1 |]
let boom: int = failwith "boom"
printfn "not run"
let after = [| 2 |]
let plain () = 4
"#;

const WORSE: &str = r#"module Worse
let value = (printfn "worse"; (Bad.after).[0] + 1)
"#;

fn compile(main: &str, others: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let main = (Path::new("Main.fs"), main);
    let others = others.iter().map(|&(name, text)| (Path::new(name), text));
    let files: Vec<_> = std::iter::once(main).chain(others).collect();
    compile_program(&FRONTEND, &files)
}

fn assert_ends(main: &str, others: &[(&str, &str)], expected: &str, code: i32) {
    let modules = compile(main, others).expect("compile F#");
    if code == 0 {
        assert_e2e_without_and_with_optimization(&modules, expected);
    }
    let [_, native] = outputs_wasm_and_native(&modules);
    for run in [native, output_wasip1_start(&modules)] {
        assert_eq!(String::from_utf8_lossy(&run.stdout), expected);
        assert_eq!(run.status.code(), Some(code), "{run:?}");
    }
}

#[test]
fn adr0325_i1_the_top_level_runs_once_in_order() {
    assert_ends(
        include_str!("adr0325_order.fs"),
        &[],
        include_str!("adr0325_order.txt"),
        0,
    );
    // The forms that only a computation expression has are errors.
    for form in ["yield 1", "return 1", "do! f"] {
        let error = compile(&format!("module Main\n{form}\n"), &[]).expect_err(form);
        let expected = "Main.fs:2:1: unsupported declaration `SeqItem`";
        assert!(error.starts_with(expected), "{form}: {error}");
    }
}

#[test]
fn adr0325_i2_other_files_run_when_a_value_is_read() {
    assert_ends(
        include_str!("adr0325_reads.fs"),
        &[("Never.fs", NEVER), ("Two.fs", TWO), ("One.fs", ONE)],
        include_str!("adr0325_reads.txt"),
        0,
    );
}

#[test]
fn adr0325_i3_a_failed_file_stays_failed() {
    assert_ends(
        include_str!("adr0325_failures.fs"),
        &[("Bad.fs", BAD), ("Worse.fs", WORSE)],
        include_str!("adr0325_failures.txt"),
        134,
    );
    let values = "module Main\nprintfn \"first\"\nlet second: int = failwith \"boom\"\n\
                  let third = (printfn \"third\"; 3)\n";
    let main = "[<EntryPoint>]\nlet main _ =\n    printfn \"main\"\n    0\n";
    let made = "raise (System.TypeInitializationException \"a\")\n";
    let error = compile(&format!("module Main\n{made}"), &[]).expect_err(made);
    let expected = "unsupported arguments of the constructor of `System.TypeInit";
    assert!(error.contains(expected), "{error}");
    for (source, thrown) in [
        (values.to_owned(), "System.Exception: boom\n"),
        (
            format!("{values}{main}"),
            "System.TypeInitializationException: ",
        ),
    ] {
        assert_ends(&source, &[], "first\n", 134);
        let [_, native] = outputs_wasm_and_native(&compile(&source, &[]).expect("compile F#"));
        let error = String::from_utf8_lossy(&native.stderr).into_owned();
        let expected = format!("Unhandled exception. {thrown}");
        assert!(error.starts_with(&expected), "{error}");
    }
}

#[test]
fn adr0325_i4_main_gives_the_exit_code() {
    for code in [0, 3] {
        let main = format!("module Main\n[<EntryPoint>]\nlet main _ =\n    {code}\n");
        assert_ends(&main, &[], "", code);
    }
    assert_ends("module Main\nlet f x = x + 1\n", &[], "", 0);
    // The first input has the entry point.
    let other = "module Other\n[<EntryPoint>]\nlet main _ = 0\n";
    let error = compile("module Main\nprintfn \"x\"\n", &[("Other.fs", other)]);
    assert_eq!(
        error.expect_err("an entry point in another file"),
        "Other.fs:3:5: the entry point must be in the first input, `Main.fs`"
    );
}

#[test]
fn adr0325_i5_only_the_attribute_makes_an_entry_point() {
    let main = "module Main\nlet main () = printfn \"x\"\n";
    assert_ends(main, &[], "", 0);
    let main = format!("{main}main ()\nlet total = 1 in printfn \"in %d\" total\n");
    assert_ends(&main, &[], "x\nin 1\n", 0);
}

#[test]
fn adr0325_i6_names_mean_what_is_written_before() {
    assert_ends(
        include_str!("adr0325_names.fs"),
        &[("Lib.fs", include_str!("adr0325_names_lib.fs"))],
        include_str!("adr0325_names.txt"),
        0,
    );
    for (source, expected) in [
        (
            "let f () = g ()\nlet g () = 1\n",
            "2:12: unresolved name `g`",
        ),
        ("let f x = M.g x\nmodule M =\n    let g x = x\n", "`M"),
        (
            "let f x = later x\nopen Lib\n",
            "2:11: unresolved name `later`",
        ),
    ] {
        let lib = ("Lib.fs", "module Lib\nlet later x = x\n");
        let error = compile(&format!("module Main\n{source}"), &[lib]).expect_err(source);
        assert!(error.contains(expected), "{source}: {error}");
    }
}
