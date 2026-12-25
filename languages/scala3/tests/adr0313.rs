//! ADR 0313: the escapes of literals and the formats of `f"…"`.
//!
//! The expected lines are the output of Scala 3.5.0 on Java 21, whose shortest digits of a
//! `Double` are those of the later versions.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)])
}

fn check(source: &str, expected: &str) {
    assert_e2e_without_and_with_optimization(&compile(source).expect("compile"), expected);
}

fn program(value: &str) -> String {
    format!("object Main {{\n  def main(a: Array[String]): Unit = println({value})\n}}\n")
}

#[test]
fn adr0313_i1_literals_match_the_compiler() {
    check(
        include_str!("adr0313/literals.scala"),
        include_str!("adr0313/literals.out"),
    );
}

#[test]
fn adr0313_i2_invalid_escapes_and_formats_are_rejected() {
    for (value, error) in [
        (r#"f"${1.5}%d""#, "invalid format `%d`"),
        (r#"f"100%""#, "invalid format `%`"),
        (r#"f"a%d""#, "invalid format `%d`"),
        (r#"f"${1}%q""#, "invalid format `%q`"),
        (r#"f"${1}%b""#, "invalid format `%b`"),
        (r#"f"${"s"}%f""#, "invalid format `%f`"),
        (r#"f"${1L}%c""#, "invalid format `%c`"),
        (r#"f"${1}%5%""#, "unsupported format `%5%`"),
        (r#"f"${1}%S""#, "unsupported format `%S`"),
        (r#"f"${BigInt(3)}%x""#, "unsupported format `%x`"),
        (r#"f"\q""#, r"invalid escape `\q`"),
        (r#""\ud83d""#, "a string cannot hold the surrogate D83D"),
    ] {
        let found = compile(&program(value)).expect_err(value);
        assert!(found.ends_with(error), "{value}: {found}");
    }
    for value in [r#""\q""#, r"'\q'", r#""\12""#] {
        assert!(compile(&program(value)).is_err(), "{value}");
    }
}

#[test]
fn adr0313_i3_formats_match_the_compiler() {
    check(
        include_str!("adr0313/formats.scala"),
        include_str!("adr0313/formats.out"),
    );
}

#[test]
fn adr0313_i3_a_value_of_an_unknown_type_stops() {
    let source = "object Main {\n  def f[A](x: A): Unit = println(f\"$x%x\")\n  \
                  def main(a: Array[String]): Unit = { f(255); f(-1) }\n}\n";
    let mods = compile(source).expect("compile");
    assert_e2e_stops_after(
        &mods,
        "ff\nMain.scala:2:36: cannot determine the type for `%x`\n",
    );
}
