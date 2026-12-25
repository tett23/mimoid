//! ADR 0324: two types with one name and different numbers of type parameters. The expected
//! outputs are those of .NET SDK 8.0.428.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(files: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let files: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &files)
}

fn assert_runs(files: &[(&str, &str)], expected: &str) {
    let modules = compile(files).expect("the program compiles");
    assert_e2e_wasm_and_native(&modules, expected);
}

/// `source` is a file whose error is at `§`.
fn assert_error(source: &str, expected: &str) {
    let before = source.split('§').next().unwrap_or_default();
    let line = before.matches('\n').count() + 1;
    let column = before.chars().rev().take_while(|c| *c != '\n').count() + 1;
    let source = source.replace('§', "");
    let error = compile(&[("Main.fs", &source)]).expect_err(&source);
    assert_eq!(
        error,
        format!("Main.fs:{line}:{column}: {expected}"),
        "{source}"
    );
}

#[test]
fn adr0324_i1_members_and_cases_stay_apart() {
    assert_runs(
        &[("Main.fs", include_str!("adr0324_members.fs"))],
        include_str!("adr0324_members.txt"),
    );
}

#[test]
fn adr0324_i1_type_tests_tell_the_types_apart() {
    assert_runs(
        &[("Main.fs", include_str!("adr0324_type_tests.fs"))],
        include_str!("adr0324_type_tests.txt"),
    );
    assert_error(
        "module Main
type Shape = Dot
type Shape<'T> = Line of 'T
let f x = x :? §Shape
",
        "unsupported type test `:? Shape`: the type of the value is not known at compile time",
    );
}

const ONE: &str = "namespace N

type Box = { A: int } with
  member this.Show() = \"plain\"
  static member Name = \"Box\"

type Shape =
  | Dot
  | Line of int

type I =
  abstract M: int -> int
";

const TWO: &str = "namespace N

type Box<'T> = { B: 'T } with
  member this.Show() = \"generic\"
  static member Name = \"Box<T>\"

type Shape<'T> =
  | Dot
  | Line of 'T * int

type I<'T> =
  abstract M: 'T -> string
";

#[test]
fn adr0324_i2_types_in_two_files() {
    let main = "module Main
open N

let show (x: Box) = x.Show()
let showAny (x: Box<int>) = x.Show()

[<EntryPoint>]
let main _ =
  printfn \"%s %s\" ({ A = 1 }.Show()) ({ B = 1 }.Show())
  printfn \"%s %s\" (show { A = 1 }) (showAny { B = 1 })
  printfn \"%s %s\" Box.Name Box<int>.Name
  let i = { new I with member _.M x = x * 2 }
  let j = { new I<int> with member _.M x = string x + \"!\" }
  printfn \"%d %s\" (i.M 2) (j.M 2)
  printfn \"%A %A\" (Shape.Line 1) (Shape<string>.Line (\"a\", 2))
  0
";
    let expected = "plain generic
plain generic
Box Box<T>
4 2!
Line 1 Line (\"a\", 2)
";
    let files = [("Main.fs", main), ("Two.fs", TWO), ("One.fs", ONE)];
    assert_runs(&files, expected);
    let files = [("Main.fs", main), ("One.fs", ONE), ("Two.fs", TWO)];
    assert_runs(&files, expected);
}

/// The last file has the last type, but the order of the files is not known.
#[test]
fn adr0324_i2_a_case_of_two_files_is_ambiguous() {
    for (main, column) in [
        ("module Main\nopen N\nlet f () = Dot\n", 12),
        (
            "module Main\nopen N\nlet f x = match x with Dot -> 1 | _ -> 2\n",
            24,
        ),
    ] {
        let files = [("Main.fs", main), ("One.fs", ONE), ("Two.fs", TWO)];
        let error = compile(&files).expect_err(main);
        let why = "ambiguous name `Dot`: two files of this module declare it";
        assert_eq!(error, format!("Main.fs:3:{column}: {why}"));
    }
}

#[test]
fn adr0324_i3_written_types_choose_by_count() {
    assert_runs(
        &[("Main.fs", include_str!("adr0324_written.fs"))],
        include_str!("adr0324_written.txt"),
    );
}

#[test]
fn adr0324_i3_a_type_that_inherits_its_name_is_an_error() {
    assert_error(
        "module Main\ntype I =\n  abstract A: int\ntype I<'T> =\n  §inherit I\n  abstract B: 'T\n",
        "unsupported member of a type: a base class",
    );
}

#[test]
fn adr0324_i4_expressions_without_type_arguments() {
    assert_runs(
        &[("Main.fs", include_str!("adr0324_expressions.fs"))],
        include_str!("adr0324_expressions.txt"),
    );
    let types = "module Main\ntype Pair<'T> = { X: 'T } with\n  static member Name = 1\n\
                 type Pair<'T, 'U> = { Y: 'T; Z: 'U } with\n  static member Name = 2\n";
    let expected = "ambiguous type `Pair`: write the type arguments, as in `Pair<_>`";
    assert_error(&format!("{types}let f () = §Pair.Name\n"), expected);
    assert_error(
        &format!("{types}let f () = §Pair<int, int, int>.Name\n"),
        "unresolved name `Pair.Name`",
    );
}

#[test]
fn adr0324_i5_patterns_take_the_last_type() {
    assert_runs(
        &[("Main.fs", include_str!("adr0324_patterns.fs"))],
        include_str!("adr0324_patterns.txt"),
    );
}

/// A name without its type is that of the last type before the place that uses it.
#[test]
fn adr0324_i5_a_later_type_is_not_in_scope() {
    assert_runs(
        &[("Main.fs", include_str!("adr0324_places.fs"))],
        include_str!("adr0324_places.txt"),
    );
}
