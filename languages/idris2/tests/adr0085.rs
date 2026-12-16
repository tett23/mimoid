//! ADR 0085: Idris 2 FromString polymorphism, %runElab derivation, builtin
//! Prelude types/interfaces, and %transform declarations.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile_all(inputs: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let inputs: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs)
}

fn assert_prints(src: &str, expected: &str) {
    let mods = compile_all(&[("Main.idr", src)]).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0085_i1_from_string_polymorphic_literal_calls_instance() {
    assert_prints(
        "module Main\n\ndata Tag = MkTag String\n\nFromString Tag where\n  fromString s = MkTag s\n\ntagName : Tag -> String\ntagName (MkTag s) = s\n\nmain : IO ()\nmain = do\n  putStrLn (tagName \"ok\")\n  putStrLn (tagName (the Tag \"two\"))\n",
        "ok\ntwo\n",
    );
}

#[test]
fn adr0085_i2_unconstrained_string_literal_defaults_to_string() {
    assert_prints(
        "module Main\n\nmain : IO ()\nmain = do\n  let s = \"hello\"\n  putStrLn s\n  putStrLn \"world\"\n",
        "hello\nworld\n",
    );
}

#[test]
fn adr0085_i1_missing_from_string_instance_is_an_error() {
    let err = compile_all(&[(
        "Main.idr",
        "module Main\n\ndata NoStr = MkN\n\nf : NoStr -> Int\nf MkN = 1\n\nmain : IO ()\nmain = printLn (f \"x\")\n",
    )])
    .expect_err("missing FromString must fail");
    assert!(err.contains("FromString"), "unexpected error: {err}");
    assert!(err.contains("NoStr"), "unexpected error: {err}");
}

#[test]
fn adr0085_i3_builtin_types_and_interfaces_work_without_declaration() {
    assert_prints(
        "module Main\n\ndata Color = R | G\n\nEq Color where\n  R == R = True\n  G == G = True\n  _ == _ = False\n  a /= b = not (a == b)\n\nShow Color where\n  show R = \"R\"\n  show G = \"G\"\n\nmain : IO ()\nmain = do\n  putStrLn (show R)\n  if R == G then putStrLn \"eq\" else putStrLn \"neq\"\n  case Just (S Z) of\n    Just (S Z) => printLn 42\n    _ => printLn 0\n",
        "R\nneq\n42\n",
    );
}

#[test]
fn adr0085_i4_run_elab_derive_synthesizes_eq_ord_show_and_constraints() {
    assert_prints(
        "module Main\n\ndata Box a = MkBox a\n\n%runElab derive \"Box\" [Eq, Ord, Show]\n%runElab derive \"Nat\" [Generic, Meta]\n\nuseGeneric : Generic Nat => Nat -> Int\nuseGeneric _ = 42\n\nmain : IO ()\nmain = do\n  putStrLn (show (MkBox 42))\n  if MkBox 1 == MkBox 1 && compare (MkBox 1) (MkBox 2) == LT then putStrLn \"ok\" else putStrLn \"bad\"\n  printLn (useGeneric Z)\n",
        "MkBox 42\nok\n42\n",
    );
}

#[test]
fn adr0085_i4_run_elab_derive_variants_compile() {
    assert_prints(
        "module Main\n\ndata Expr = Lit Int | Add Expr Expr\ndata Tree a = Leaf a\n\n%runElab deriveIndexed \"Tree\" [Eq, Show]\n%runElab deriveMutual [\"Expr\"] [Eq, Show, Hashable]\n\nmain : IO ()\nmain = do\n  putStrLn (show (Leaf 7))\n  if Leaf 1 == Leaf 1 && Lit 1 == Lit 1 then printLn 42 else printLn 0\n",
        "Leaf 7\n42\n",
    );
}

#[test]
fn adr0085_i5_unsupported_run_elab_is_still_reported() {
    let err = compile_all(&[("Main.idr", "module Main\n\n%runElab unknownElabAction\n")])
        .expect_err("unknown %runElab must fail");
    assert!(
        err.contains("unsupported declaration `RunElabDecl`"),
        "unexpected error: {err}"
    );
}

#[test]
fn adr0085_i6_transform_decl_is_ignored() {
    assert_prints(
        "module Main\n\nf : Int -> Int\nf x = x\n\n%transform \"t\" f x = x\n\nmain : IO ()\nmain = printLn (f 42)\n",
        "42\n",
    );
}
