//! ADR 0063: F# active patterns choose the arm of the case that the definition returns.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(src: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), src)])
}

#[test]
fn adr0063_i3_fsharp_active_pattern_selects_the_returned_case() {
    let src = r#"module Main
let (|Even|Odd|) n = if n % 2 = 0 then Even else Odd
[<EntryPoint>]
let main _ =
  match 3 with
  | Even -> printfn "even"
  | Odd -> printfn "odd"
  0
"#;
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "odd\n");
}

#[test]
fn adr0063_i3_fsharp_partial_active_pattern_matches_some() {
    let src = r#"module Main
let (|Pos|_|) n = if n > 0 then Some n else None
[<EntryPoint>]
let main _ =
  printfn "%d" (match 5 with Pos x -> x | _ -> 0)
  0
"#;
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "5\n");
}

#[test]
fn adr0063_i3_fsharp_active_pattern_case_with_a_value() {
    let src = r#"module Main
let (|Neg|NonNeg|) n = if n < 0 then Neg (0 - n) else NonNeg n
let abs n =
  match n with
  | Neg m -> m
  | NonNeg m -> m
[<EntryPoint>]
let main _ =
  printfn "%d" (abs -7 + abs 35)
  0
"#;
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

#[test]
fn adr0063_i3_fsharp_active_pattern_with_an_argument_falls_through_the_clauses() {
    let src = r#"module Main
let (|Div|_|) d n = if n % d = 0 then Some (n / d) else None
let f n =
  match n with
  | Div 15 _ -> 0
  | Div 3 _ -> 3
  | Div 5 q -> 500 + q
  | _ -> 1
[<EntryPoint>]
let main _ =
  printfn "%d" (f 30)
  printfn "%d" (f 9)
  printfn "%d" (f 10)
  printfn "%d" (f 7)
  0
"#;
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "0\n3\n502\n1\n");
}

#[test]
fn adr0063_i3_fsharp_nested_active_pattern_works_and_unsupported_or_is_error() {
    let ok_src = r#"module Main
let (|Even|Odd|) n = if n % 2 = 0 then Even else Odd
[<EntryPoint>]
let main _ =
  match (3, 4) with
  | (Even, _) -> printfn "even"
  | _ -> printfn "other"
  match (2, 4) with
  | (Even, _) -> printfn "even"
  | _ -> printfn "other"
  0
"#;
    let mods = compile(ok_src).expect("nested active pattern compiles");
    assert_e2e_wasm_and_native(&mods, "other\neven\n");

    let nested_or_src = r#"module Main
let (|Even|Odd|) n = if n % 2 = 0 then Even else Odd
[<EntryPoint>]
let main _ =
  match Some 3 with
  | Some (Even | Odd) -> printfn "hit"
  | _ -> printfn "other"
  0
"#;
    let err =
        compile(nested_or_src).expect_err("nested active pattern inside or-pattern must error");
    assert!(err.contains("unsupported pattern"), "{err}");
}
