//! ADR 0317: ranges, comprehensions, `use`, powers, exceptions and type tests of F#. The `.txt`
//! files are what .NET SDK 8.0.428 prints for the programs of the same name.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_wasm_and_native, outputs_wasm_and_native,
};
use std::path::Path;

const ERRORS: &str = "module Errors\nlet message (e: exn) = e.Message\n";

fn compile(main: &str, others: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let main = (Path::new("Main.fs"), main);
    let others = others.iter().map(|&(name, text)| (Path::new(name), text));
    let files: Vec<_> = std::iter::once(main).chain(others).collect();
    compile_program(&FRONTEND, &files)
}

fn program(declarations: &str, statements: &str) -> String {
    format!(
        "module Main\n{declarations}\n[<EntryPoint>]\nlet main _ =\n  {}\n  0\n",
        statements.replace('\n', "\n  ")
    )
}

fn assert_prints(main: &str, others: &[(&str, &str)], expected: &str) {
    let modules = compile(main, others).expect("compile F#");
    assert_e2e_wasm_and_native(&modules, expected);
}

fn assert_error(declarations: &str, statements: &str, expected: &str) {
    let error = compile(&program(declarations, statements), &[]).expect_err(statements);
    assert!(error.contains(expected), "{statements}: {error}");
}

#[test]
fn adr0317_i1_ranges_have_the_elements_of_dotnet() {
    assert_prints(
        include_str!("adr0317_ranges.fs"),
        &[("Errors.fs", ERRORS)],
        include_str!("adr0317_ranges.txt"),
    );
    // A value that is not a collection does not give elements.
    for value in ["3", "(Some 1)"] {
        let loops = "let f xs = for x in xs do printfn \"item\"";
        let source = program(loops, &format!("printfn \"start\"\nf {value}"));
        let modules = compile(&source, &[]).expect("compile F#");
        assert_e2e_stops_after(
            &modules,
            "start\nMain.fs:2:21: cannot iterate over this value\n",
        );
    }
    let range = "unsupported operator `..` for the type `bigint`";
    assert_error("", "printfn \"%A\" [1I .. 2I]", range);
}

/// The operands of these ranges have no type when the program is compiled.
#[test]
fn adr0317_i1_ranges_of_unknown_types_have_the_elements_of_dotnet() {
    assert_prints(
        include_str!("adr0317_unknown_ranges.fs"),
        &[],
        include_str!("adr0317_unknown_ranges.txt"),
    );
    // Distinct call sites of `let inline f a b = [a .. b]` are monomorphized (ADR 0470),
    // so `uint64`/`int` and `int`/`float32` each keep their own type.
    for (first, second, expected) in [
        (
            "f 1UL 2UL |> List.length",
            "f -1 1 |> List.length",
            "2\n3\n",
        ),
        (
            "f 1 2 |> List.length",
            "f 1.5f 2.5f |> List.length",
            "2\n2\n",
        ),
    ] {
        let statements = format!("printfn \"%d\" ({first})\nprintfn \"%d\" ({second})");
        assert_prints(
            &program("let inline f a b = [a .. b]", &statements),
            &[],
            expected,
        );
    }
    let bigint_range = program(
        "let inline f a b = [a .. b]",
        "printfn \"%d\" (f 1I 2I |> List.length)",
    );
    assert_eq!(
        compile(&bigint_range, &[]).unwrap_err(),
        "Main.fs:2:21: unsupported operator `..` for the type `bigint`"
    );
    let poly = program(
        "let inline f a b = [a .. b]\nlet callPoly a b = f a b",
        "printfn \"%d\" (f 1UL 2UL |> List.length)\nprintfn \"%d\" (callPoly -1 1 |> List.length)",
    );
    let modules = compile(&poly, &[]);
    assert_e2e_stops_after(
        &modules.expect("compile F#"),
        "2\nMain.fs:2:21: cannot determine the type for `..`\n",
    );
}

#[test]
fn adr0317_i2_range_operands_are_evaluated_once_in_order() {
    let source = program(
        "let tick s x = printf \"%s\" s; x",
        "for i in tick \"a\" 1 .. tick \"b\" 2 .. tick \"c\" 5 do printf \" %d\" i\n\
         printfn \"\"\n\
         printfn \" %A\" [tick \"a\" 5 .. tick \"b\" -2 .. tick \"c\" 1]\n\
         printfn \" %A\" [tick \"a\" 'a' .. tick \"b\" 'c']\n\
         for x in tick \"a\" 0.5 .. tick \"b\" 1.0 do printfn \" %.1f\" x\n\
         for x in tick \"a\" [1; 2] do printfn \" %d\" x",
    );
    let expected = "abc 1 3 5\nabc [5; 3; 1]\nab ['a'; 'b'; 'c']\nab 0.5\na 1\n 2\n";
    assert_prints(&source, &[], expected);
}

#[test]
fn adr0317_i3_comprehensions_collect_in_source_order() {
    assert_prints(
        include_str!("adr0317_comprehensions.fs"),
        &[],
        include_str!("adr0317_comprehensions.txt"),
    );
}

/// `Command` and `Command<'T>` are two classes (ADR 0324), and an assignment to a property reaches
/// the fields of the base.
#[test]
fn adr0317_i7_a_generic_class_inherits_one_of_its_name() {
    assert_prints(
        include_str!("adr0317_generic_base.fs"),
        &[],
        include_str!("adr0317_generic_base.txt"),
    );
}

#[test]
fn adr0317_i4_use_disposes_once_at_the_end_of_its_scope() {
    assert_prints(
        include_str!("adr0317_scopes.fs"),
        &[("Base.fs", include_str!("adr0317_base.fs"))],
        include_str!("adr0317_scopes.txt"),
    );
    for value in ["3", "[1]"] {
        let modules = compile(
            &program("", &format!("use x = {value}\nprintfn \"a\"")),
            &[],
        );
        assert_e2e_stops_after(
            &modules.expect("compile F#"),
            "a\nMain.fs:5:11: cannot dispose of this value\n",
        );
    }
}

#[test]
fn adr0317_i5_powers_match_dotnet() {
    assert_prints(
        include_str!("adr0317_powers.fs"),
        &[],
        include_str!("adr0317_powers.txt"),
    );
}

#[test]
fn adr0317_i6_exceptions_keep_their_type_and_message() {
    assert_prints(
        include_str!("adr0317_exceptions.fs"),
        &[],
        include_str!("adr0317_exceptions.txt"),
    );
}

/// The first line is that of .NET, which writes the calls after it.
#[test]
fn adr0317_i6_an_exception_without_a_handler_ends_the_program() {
    let library = "namespace My.Lib\n\
                   exception Bad of int\n\
                   module Inner =\n  module Deep =\n    exception Worst\n";
    for (statement, expected) in [
        ("failwith \"boom\"", "System.Exception: boom"),
        ("failwith \"\"", "System.Exception"),
        (
            "invalidArg \"x\" \"m\"",
            "System.ArgumentException: m (Parameter 'x')",
        ),
        ("raise (Own (4, \"a\"))", "Main+Own: Own (4, \"a\")"),
        ("raise (My.Lib.Bad 4)", "My.Lib.Bad: Bad 4"),
        (
            "raise My.Lib.Inner.Deep.Worst",
            "My.Lib.Inner+Deep+Worst: Worst",
        ),
    ] {
        let source = program(
            "exception Own of int * string",
            &format!("printfn \"start\"\n{statement}"),
        );
        let modules = compile(&source, &[("Lib.fs", library)]).expect("compile F#");
        let [wasm, native] = outputs_wasm_and_native(&modules);
        assert!(!wasm.status.success(), "{wasm:?}");
        assert_eq!(native.status.code(), Some(134), "{native:?}");
        for output in [wasm, native] {
            assert_eq!(String::from_utf8_lossy(&output.stdout), "start\n");
            let expected = format!("Unhandled exception. {expected}\n");
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(error.starts_with(&expected), "{output:?}");
        }
    }
}

#[test]
fn adr0317_i7_objects_keep_the_type_of_their_value() {
    assert_prints(
        include_str!("adr0317_types.fs"),
        &[],
        include_str!("adr0317_types.txt"),
    );
    assert_prints(
        include_str!("adr0317_objects.fs"),
        &[],
        include_str!("adr0317_objects.txt"),
    );
    assert_prints(
        include_str!("adr0317_sequences.fs"),
        &[],
        include_str!("adr0317_sequences.txt"),
    );
}

/// The type of the value is not known in a function for values of every type, but a class tells it.
#[test]
fn adr0317_i7_objects_of_unknown_types_stop_at_a_test() {
    let declarations = "type C() =\n  member _.X = 1\n\
                        let isNull x = match box x with null -> true | _ -> false\n\
                        let isC x = match box x with :? C -> true | _ -> false\n\
                        let isText x = match (x :> obj) with :? string -> true | _ -> false\n\
                        let same a b = (a = b)";
    let known = "printfn \"%b %b\" (isNull \"a\") (isNull (null: obj))\n\
                 printfn \"%b %b\" (isC (C ())) (isC 1)";
    assert_prints(
        &program(declarations, known),
        &[],
        "false true\ntrue false\n",
    );
    let unknown = "cannot determine the type of this value";
    for (statement, expected) in [
        ("isNull 0", format!("Main.fs:4:33: {unknown}")),
        ("isText \"a\"", format!("Main.fs:6:41: {unknown}")),
        (
            "box (Seq.map id [1]) :? int list",
            format!("Main.fs:10:41: {unknown}"),
        ),
        (
            "same (box 1) (box 1)",
            "cannot compare a value of the type `obj`".to_owned(),
        ),
    ] {
        let source = program(declarations, &format!("printfn \"%b\" ({statement})"));
        let modules = compile(&source, &[]).expect("compile F#");
        assert_e2e_stops_after(&modules, &format!("{expected}\n"));
    }
}

#[test]
fn adr0317_i7_type_tests_do_not_guess() {
    let classes = "type A() =\n  member _.X = 1\ntype B() =\n  inherit A()";
    assert_prints(
        &program(
            classes,
            "let kind (a: A) = match a with :? B -> \"B\" | _ -> \"A\"\n\
             printfn \"%s %s\" (kind (A ())) (kind (B ()))",
        ),
        &[],
        "A B\n",
    );
    let unknown = "the type of the value is not known";
    assert_error("", "let f x = x :? int\nprintfn \"a\"", unknown);
    // An exception that the frontend does not know has no place in the order of the types.
    assert_error(
        "",
        "try printfn \"a\" with :? System.IO.IOException -> ()",
        unknown,
    );
    for ty in ["seq<obj>", "obj[]", "System.IO.IOException"] {
        assert_error("", &format!("printfn \"%b\" (box 1 :? {ty})"), unknown);
    }
    // The header of a value does not tell the arguments of the type of its base.
    assert_error(
        "type A<'T>(x: 'T) =\n  member _.X = x\ntype B() =\n  inherit A<int>(1)",
        "printfn \"%b\" (box (B ()) :? A<int>)",
        unknown,
    );
    for value in ["box 1 = box 1", "[box 1] = []"] {
        assert_error(
            "",
            &format!("printfn \"%b\" ({value})"),
            "unsupported operator `=`",
        );
    }
    // .NET compares these by their fields or by their identity.
    assert_error(
        "exception E of int",
        "printfn \"%b\" (E 1 = E 1)",
        "unsupported operator `=` for the type `exn`",
    );
    assert_error(
        "exception E of int",
        "printfn \"%b\" ([Some (E 1)] <> [])",
        "unsupported operator `<>`",
    );
}
