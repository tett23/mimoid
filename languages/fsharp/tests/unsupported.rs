//! The forms of F# without a lowering are errors with their position: no form is left out or
//! compiled to another value.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use std::path::Path;

/// The error of the module with the lines `marked` is at the mark `§`, and is `expected`.
#[track_caller]
fn assert_error(marked: &str, expected: &str) {
    let (before, after) = marked.split_once('§').expect("a mark");
    // The first line of the file is `module Main`.
    let line = before.matches('\n').count() + 2;
    let column = before.rsplit('\n').next().unwrap_or(before).chars().count() + 1;
    let source = format!("module Main\n{before}{after}\n");
    let error = compile_program(&FRONTEND, &[(Path::new("Main.fs"), &source)]).expect_err(marked);
    assert_eq!(error, format!("Main.fs:{line}:{column}: {expected}"));
}

#[test]
fn expressions_without_a_lowering_are_errors() {
    let cases = [
        ("let f () = §lazy 1", "lazy 1"),
        ("let f (x: bool) = §assert x", "assert x"),
        ("let f () = §\"a\"B", "\"a\"B"),
        ("let f (x: int) = §fixed x", "fixed x"),
        ("let f x = §match! x with y -> y", "match! x with y -> y"),
        ("let f x = §<@ x @>", "<@ x @>"),
        ("let f () = §{| X = 1 |}", "{| X = 1 |}"),
        ("let f () =\n  §yield 1\n  2", "yield 1"),
        ("let f g =\n  §use x = g ()\n  x", "use x = g ()"),
        ("let f (r: int ref) = §r := 1", "r := 1"),
        ("let f (s: string) = s§.[1..]", ".[1..]"),
        ("let f (a: int[]) = a§.[^1]", ".[^1]"),
        (
            "type R = { mutable X: int }\nlet f (r: R) = §r.X <- 1",
            "r.X <- 1",
        ),
        (
            "type I =\n  abstract F: int -> int\n  abstract G: int -> int\n\
             let f () = { §new I with member _.F x = x }",
            "new I with member _.F x = x",
        ),
    ];
    for (source, text) in cases {
        assert_error(source, &format!("unsupported expression `{text}`"));
    }
}

#[test]
fn declarations_without_a_lowering_are_errors() {
    let cases = [
        ("let §(a, b) = (1, 2)", "Binding"),
        ("let f n =\n  let rec §x = n\n  x", "Binding"),
        ("§open type System.Math", "OpenDecl"),
    ];
    for (source, rule) in cases {
        assert_error(source, &format!("unsupported declaration `{rule}`"));
    }
}

#[test]
fn members_without_a_lowering_are_errors() {
    let cases = [
        ("§inherit obj()", "a base class"),
        (
            "§interface System.IDisposable with\n    member _.Dispose() = ()",
            "the implementation of an interface",
        ),
        ("§new(x: int) = T()", "another constructor"),
        (
            "§static let x = 1\n  member _.X = x",
            "a static `let` or `do`",
        ),
        (
            "§member val X = 0 with get, set",
            "a property with its own storage",
        ),
        ("§abstract F: int -> int", "an abstract member of a class"),
        (
            "let mutable x = 0\n  §member _.X with get() = x and set v = x <- v",
            "the `set` of a property",
        ),
        (
            "§override _.Equals(other) = true",
            "a definition of equality",
        ),
    ];
    for (members, what) in cases {
        let source = format!("type T() =\n  {members}");
        assert_error(&source, &format!("unsupported member of a type: {what}"));
    }
    assert_error(
        "type T() =\n  member _.A(x: int) = x\n  §member _.A(x: string) = 0",
        "unsupported overloaded member `A`",
    );
    assert_error(
        "let size x = x + 1\ntype T() =\n  let §size x = x + 2\n  member _.F(x: int) = size x",
        "unsupported function `size` of a class in its members",
    );
}

#[test]
fn two_types_of_one_name_are_an_error() {
    let expected = |name| {
        format!("unsupported type `{name}`: another type has this name and other type parameters")
    };
    for source in [
        "type Box = { A: int }\ntype §Box<'T> = { B: 'T }",
        "type Box<'T> = { B: 'T }\ntype §Box<'T, 'U> = { C: 'T; D: 'U }",
        "type Box<'T> = { B: 'T }\ntype §Box = Box<int>",
        "type Box = { A: int }\nand §Box<'T>(x: 'T) =\n  member _.X = x",
        // The base would be the type itself.
        "type Box =\n  abstract A: int\ntype §Box<'T> =\n  inherit Box\n  abstract B: 'T\n\
         let f (b: Box<int>) = b.A",
    ] {
        assert_error(source, &expected("Box"));
    }
    let inputs = [
        (
            Path::new("Main.fs"),
            "namespace N\ntype Box<'T> = { B: 'T }\nmodule Main =\n  let f () = 1",
        ),
        (
            Path::new("Other.fs"),
            "namespace N\ntype Box = { A: int }\nmodule Other =\n  let f () = Main.f ()",
        ),
    ];
    let error = compile_program(&FRONTEND, &inputs).expect_err("two types");
    assert_eq!(error, format!("Other.fs:2:6: {}", expected("Box")));
}

#[test]
fn types_of_one_name_in_two_modules_and_more_members_are_accepted() {
    let source = "module Main
module A =
  type Box = { A: int }
module B =
  type Box<'T> = { B: 'T }
  type Box<'T> with
    member this.Get() = this.B
  let g (x: Box<int>) = x.Get()
let f (x: A.Box) = x.A
";
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("two modules");
}

#[test]
fn an_index_and_a_length_need_a_known_collection() {
    assert_error(
        "let f (xs: Map<int, int>) = xs§.[0]",
        "unsupported index of a value that is not an array, a string or a list",
    );
}

#[test]
fn a_conversion_to_float_without_a_lowering_is_an_error() {
    for (line, ty) in [
        ("let f () = §float \"1.5\"", "string"),
        ("let f () = §float 1UL", "uint64"),
    ] {
        let expected = format!("unsupported operator `float` for the type `{ty}`");
        assert_error(line, &expected);
    }
}
