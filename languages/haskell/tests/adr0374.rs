//! ADR 0374: layout in an implicit let inside a braced do.

use mimoid_hs::lower::parse_module;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn assert_prints_42(source: &str) {
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, "42\n");
}

#[test]
fn adr0374_i1_a1_preserve_outer_semicolon() {
    // The semicolon is left of the declaration column, while print is right of it.
    assert_prints_42(
        r#"module Main where
main = do { digits <- pure [41 :: Int]
          ; let n = sum digits + 1
          ;       print (id n)
          }
"#,
    );
}

#[test]
fn adr0374_i1_i2_a1_preserve_inner_separator() {
    assert_prints_42(
        r#"module Main where
main = do { let x = 40; y = x + 2
          ; print y
          }
"#,
    );
}

#[test]
fn adr0374_i2_i3_a1_preserve_existing_do_forms() {
    assert_prints_42(
        r#"module Main where
main = do { digits <- pure [41 :: Int]
          ; let { n = sum digits + 1 }
          ; print (id n)
          }
"#,
    );
    assert_prints_42(
        r#"module Main where
main = do
  let x = 40; y = x + 2
  print y
"#,
    );
}

#[test]
#[ignore = "requires the fixed upstream Parsec checkout"]
fn adr0374_a2_parse_pinned_parsec_token() {
    let path = std::env::var_os("MIMOID_ADR0374_PARSEC_TOKEN")
        .expect("set MIMOID_ADR0374_PARSEC_TOKEN to the pinned upstream Token.hs");
    let source = std::fs::read_to_string(&path).expect("read Token.hs");
    parse_module(&source).expect("parse entire Token.hs");
}
