//! ADR 0062: `parameters` and `using` blocks, and interfaces with determining parameters.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile_main(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)])
}

fn assert_prints(src: &str, expected: &str) -> Vec<FrontendCoreModule> {
    let mods = compile_main(src).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
    mods
}

fn assert_error(src: &str, want: &str) {
    let err = compile_main(src).expect_err("must not compile");
    assert!(err.contains(want), "want `{want}`, got: {err}");
}

/// The number of parameters of the lowered function `name`.
fn lowered_params(mods: &[FrontendCoreModule], name: &str) -> usize {
    mods[0]
        .funcs
        .iter()
        .find(|f| f.name == name)
        .map(|f| f.params.len())
        .unwrap_or_else(|| panic!("no function `{name}`"))
}

const ADD: &str = "parameters (n : Int)\n  add : Int -> Int\n  add x = x + n\n\n  twice : Int -> Int\n  twice x = add (add x)\n\n";

const CONV: &str =
    "interface Conv a b | a where\n  conv : a -> b\n\nConv Int String where\n  conv = show\n\n";

const CONV_BOOL: &str = "Conv Int Bool where\n  conv x = x > 0\n\n";

#[test]
fn adr0062_i1_parameters_block_function_is_called_with_the_parameters_from_outside() {
    assert_prints(
        &format!("module Main\n\n{ADD}main : IO ()\nmain = printLn (add 1 41)\n"),
        "42\n",
    );
}

#[test]
fn adr0062_i2_calls_inside_a_parameters_block_pass_the_parameters() {
    assert_prints(
        &format!("module Main\n\n{ADD}main : IO ()\nmain = printLn (twice 1 40)\n"),
        "42\n",
    );
}

#[test]
fn adr0062_i2_nested_parameters_blocks_put_outer_parameters_first() {
    assert_prints(
        "module Main\n\nparameters (a : Int)\n  parameters (b : Int)\n    d : Int\n    d = a - b\n\nmain : IO ()\nmain = printLn (d 50 8)\n",
        "42\n",
    );
}

#[test]
fn adr0062_i3_erased_parameters_are_not_arguments_of_the_lowered_function() {
    let mods = assert_prints(
        "module Main\n\nparameters (0 t : Type) (n : Int)\n  konst : t -> Int\n  konst _ = n\n\nmain : IO ()\nmain = printLn (konst String 42 \"x\")\n",
        "42\n",
    );
    assert_eq!(lowered_params(&mods, "Main__konst"), 2);
}

#[test]
fn adr0062_i4_using_constraint_is_a_constraint_of_the_declaration() {
    assert_prints(
        "module Main\n\nusing (Show a)\n  sh : a -> String\n  sh = show\n\nmain : IO ()\nmain = putStrLn (sh (the Int 1))\n",
        "1\n",
    );
    // With an interface of the program, the body needs the constraint as a given.
    assert_prints(
        "module Main\n\ninterface Sz a where\n  sz : a -> Int\n\nSz Int where\n  sz x = x + 1\n\nusing (Sz a)\n  sz2 : a -> Int\n  sz2 x = sz x + sz x\n\nmain : IO ()\nmain = printLn (sz2 (the Int 1))\n",
        "4\n",
    );
}

#[test]
fn adr0062_i4_using_name_binder_is_an_implicit_argument() {
    let mods = assert_prints(
        "module Main\n\nusing (a : Type)\n  ident : a -> a\n  ident x = x\n\nmain : IO ()\nmain = printLn (ident (the Int 5))\n",
        "5\n",
    );
    assert_eq!(lowered_params(&mods, "Main__ident"), 1);
}

#[test]
fn adr0062_i5_determining_parameter_chooses_the_implementation() {
    assert_prints(
        &format!(
            "module Main\n\n{CONV}main : IO ()\nmain = putStrLn (conv (the Int 1) ++ \"!\")\n"
        ),
        "1!\n",
    );
}

#[test]
fn adr0062_i6_overlapping_implementations_are_ambiguous_where_used() {
    assert_error(
        &format!(
            "module Main\n\n{CONV}{CONV_BOOL}main : IO ()\nmain = printLn (conv (the Int 1))\n"
        ),
        "13:17: ambiguous implementation of `Conv` for `Int`",
    );
}

#[test]
fn adr0062_i6_overlapping_implementations_compile_when_unused() {
    assert_prints(
        &format!("module Main\n\n{CONV}{CONV_BOOL}main : IO ()\nmain = putStrLn \"ok\"\n"),
        "ok\n",
    );
}
