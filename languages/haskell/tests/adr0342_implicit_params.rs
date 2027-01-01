use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

#[test]
fn adr0342_i1_ground_implicit_parameters_are_lazy_and_lexical() {
    let source = r#"{-# LANGUAGE ImplicitParams #-}
f :: (?colors :: Bool) => Int -> Bool
f _ = ?colors
main :: IO ()
main = do
  let ?colors = False
  print (f 0)
  print (let ?colors = True in f 1)
  print (let ?x = error "should stay lazy" in True)
"#;
    assert_e2e_wasm_and_native(
        &compile_program(&[SourceText::utf8("Main.hs", source)]).unwrap(),
        "False\nTrue\nTrue\n",
    );
}

#[test]
fn adr0342_i2_normal_question_mark_operator_is_unchanged() {
    let source = "module Main where\n(?) :: Int -> Int -> Int\nx ? y = x + y\nmain = let value = 2 in print (40 ?value)\n";
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "42\n");
}

#[test]
fn adr0342_i3_rejects_mismatched_shadowing() {
    let source = r#"{-# LANGUAGE ImplicitParams #-}
f :: (?x :: Bool) => Int -> Bool
f _ = ?x
main = let ?x = False in print (let ?x = 'x' in f 0)
"#;
    let error = compile_program(&[SourceText::utf8("Main.hs", source)]).unwrap_err();
    assert!(error.contains("Char") && error.contains("Bool"), "{error}");
}
