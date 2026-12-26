//! ADR 0319: F# sequences compute their items when they are read. The `.txt` files are what .NET
//! SDK 8.0.428 prints for the programs of the same name.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use std::path::Path;

macro_rules! assert_prints_like_dotnet {
    ($name:literal) => {
        assert_e2e_without_and_with_optimization(
            &compile(include_str!(concat!("adr0319_", $name, ".fs"))).expect($name),
            include_str!(concat!("adr0319_", $name, ".txt")),
        )
    };
}

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
}

/// A program with the sequence `s` that computes `value` after the declaration `before`.
fn program(before: &str, value: &str) -> String {
    format!(
        "module Main\nlet s = seq {{ yield 1 }}\n{before}\n[<EntryPoint>]\nlet main _ =\n    \
         printfn \"%b\" ({value})\n    0\n"
    )
}

#[test]
fn adr0319_i1_elements_are_computed_when_read() {
    assert_prints_like_dotnet!("reads");
    assert_prints_like_dotnet!("delayed");
    assert_prints_like_dotnet!("messages");
    // `%A` reads one item more than it writes.
    assert_prints_like_dotnet!("shown");
    assert_prints_like_dotnet!("errors");
}

#[test]
fn adr0319_i2_reading_twice_computes_twice() {
    assert_prints_like_dotnet!("caches");
}

#[test]
fn adr0319_i3_finalizers_run_once_from_the_inside() {
    assert_prints_like_dotnet!("finalizers");
    assert_prints_like_dotnet!("stops");
}

#[test]
fn adr0319_i4_lists_arrays_and_strings_are_sequences() {
    assert_prints_like_dotnet!("kinds");
    assert_prints_like_dotnet!("origins");
    assert_prints_like_dotnet!("sets");
}

#[test]
fn adr0319_i5_tail_yields_do_not_grow_the_stack() {
    assert_prints_like_dotnet!("deep");
}

#[test]
fn adr0319_i6_other_values_stop_the_program() {
    for (before, value, message) in [
        (
            "let len x = Seq.length x",
            "len (Some 1) = 0",
            "cannot read this value as a sequence\n",
        ),
        (
            "let each x = for _ in x do printf \"item\"",
            "each (Some 1); true",
            "Main.fs:3:23: cannot iterate over this value\n",
        ),
        (
            "let all x = [ yield! x ]",
            "List.length (all 3) = 0",
            "Main.fs:3:22: cannot iterate over this value\n",
        ),
        (
            "let eq a b = a = b",
            "eq s s",
            "cannot compare a value of the type `seq`\n",
        ),
        (
            "let eq a b = a = b",
            "eq [[]; [s]] []",
            "cannot compare a value of the type `seq`\n",
        ),
    ] {
        let modules = compile(&program(before, value)).expect(value);
        assert_e2e_stops_after(&modules, message);
    }
    for (value, expected) in [
        (
            "(let f (x: seq<'a>) = sprintf \"%A\" x in f s) <> \"\"",
            "6:41: cannot determine the type for `%A`",
        ),
        (
            "s < s",
            "6:21: unsupported operator `<` for the type `seq int`",
        ),
        (
            "List.max [s] = s",
            "6:19: unsupported operator `List.max` for the type `seq int`",
        ),
        (
            "Set.isEmpty (Set.ofList [s])",
            "6:32: unsupported operator `Set.ofList` for the type `seq int`",
        ),
        (
            "string s = \"\"",
            "6:19: unsupported `string` of the type `seq int`",
        ),
    ] {
        let error = compile(&program("", value)).expect_err(value);
        assert_eq!(error, format!("Main.fs:{expected}"));
    }
}

/// `=` of an unknown type looks for sequences only in programs that may make one, in any input.
#[test]
fn adr0319_i6_only_programs_with_sequences_look_for_them() {
    /// `each { for … }` gives the range itself.
    const EACH: &str = "type Each() =\n    member _.Yield(x) = x\n    member _.For(xs, f) = xs\nlet each = Each()\n";
    let same = "module Same\nlet same a b = a = b\n";
    let compile_with = |value: &str| {
        let main = format!(
            "module Main\n{EACH}[<EntryPoint>]\nlet main _ =\n    printfn \"%b\" (Same.same {value})\n    0\n"
        );
        let inputs = [(Path::new("Main.fs"), &*main), (Path::new("Same.fs"), same)];
        compile_program(&FRONTEND, &inputs).expect(value)
    };
    let looks = |modules: &[FrontendCoreModule]| {
        let mut funcs = modules.iter().flat_map(|m| &m.funcs);
        funcs.any(|f| f.name.contains("without_sequence"))
    };
    let numbers = compile_with("1 1");
    assert!(!looks(&numbers));
    assert_e2e_without_and_with_optimization(&numbers, "true\n");
    for value in [
        "(seq { yield 1 }) (seq { yield 1 })",
        "(Seq.map id [1]) (Seq.map id [1])",
        "(each { for x in 1 .. 2 do yield x }) 0",
    ] {
        let modules = compile_with(value);
        assert!(looks(&modules), "{value}");
        assert_e2e_stops_after(&modules, "cannot compare a value of the type `seq`\n");
    }
}
