//! ADR 0313: the escapes of the literals are those of Koka 3.2.9.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    let mods = compile(source).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0313_i1_literals_match_the_compiler() {
    assert_prints(
        r###"fun main()
  println('\u00e9'.int)
  println("caf\u00e9".count)
  println("\U01F600".count)
  println(r"a\nb")
  println(r#"a"\n"b"#)
  println(r##"a"#b"##)
  println("\uD83D\uDE00".list.map(fn(c) c.int).show)
  println("a\uD800b".list.map(fn(c) c.int).show)
  println('\uD800'.int)
  println("a\tb\\\'\"\x41")
  println('\n'.int)
  println('\U01F600'.int)
"###,
        "233\n4\n1\na\\nb\na\"\\n\"b\na\"#b\n[65533,65533]\n[97,65533,98]\n55296\na	b\\'\"A\n10\n128512\n",
    );
    // Koka 3.2.9 reads two other characters here; the number of the escape is 0.
    assert_prints(
        r#"fun main()
  println("a\x00b".list.map(fn(c) c.int).show)
"#,
        "[97,0,98]\n",
    );
}

#[test]
fn adr0313_i2_invalid_escapes_and_formats_are_rejected() {
    let error = |literal: &str| {
        compile(&format!("fun main()\n  println({literal}.show)\n")).expect_err("error")
    };
    for literal in [r#""\U110000""#, r"'\U110000'"] {
        let e = error(literal);
        assert_eq!(e, "main.kk:2:11: invalid escape `\\U`: 110000 is too large");
    }
    assert!(error(r#""\12""#).contains("syntax error"));
}

#[test]
fn adr0313_i4_unknown_escapes_are_kept_only_where_the_language_keeps_them() {
    let source = "fun main()\n  println(\"\\q\")\n";
    assert!(compile(source).expect_err("error").contains("syntax error"));
}
