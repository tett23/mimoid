//! ADR 0316: the `var` fields of a `case class`, `copy`, and functions without parameters.
//!
//! The expected lines are the output of Scala 3.5.0.

use mimoid::frontend_ir::{FrontendCoreModule, PrimOp};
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
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

macro_rules! check_file {
    ($name:literal) => {
        check(
            include_str!(concat!("adr0316/", $name, ".scala")),
            include_str!(concat!("adr0316/", $name, ".out")),
        )
    };
}

#[test]
fn adr0316_a1_programs_print_as_in_the_reference() {
    check_file!("reference");
    check_file!("cases");
}

#[test]
fn adr0316_i1_aliases_see_an_assignment() {
    check_file!("aliases");
}

#[test]
fn adr0316_i2_copies_do_not_share_mutable_fields() {
    check_file!("copies");
}

#[test]
fn adr0316_i3_patterns_read_the_field_once() {
    check_file!("patterns");
}

#[test]
fn adr0316_i5_receiver_index_and_value_run_once_in_order() {
    check_file!("order");
}

#[test]
fn adr0316_i6_unknown_targets_are_errors() {
    for (stmt, target) in [
        ("p.y = 3", "p.y"),
        ("p.z = 3", "p.z"),
        ("f(1) = 3", "f(1)"),
        ("p = p", "p"),
    ] {
        let source = format!(
            "case class P(var x: Int, y: Int)\nobject Main {{\n  def f(n: Int): Int = n\n  \
             def main(a: Array[String]): Unit = {{ val p = P(1, 2); {stmt} }}\n}}\n"
        );
        let err = compile(&source).expect_err(stmt);
        let wanted = format!("unsupported assignment target `{target}`");
        assert!(err.ends_with(&wanted), "{stmt}: {err}");
    }
}

/// The frontend does not know the type `Missing`, whose values can be arrays or have `update`.
#[test]
fn adr0316_i6_an_element_of_an_unknown_value_stops_the_program() {
    let mods = compile(
        r#"class U { def update(i: Int, v: Int): Unit = println("update") }
object Main {
  def set(e: Missing): Unit = { e(0) = 1 }
  def main(a: Array[String]): Unit = { println("a"); set(new U) }
}
"#,
    );
    let text = "a\nMain.scala:3:33: cannot determine the type for `update`\n";
    assert_e2e_stops_after(&mods.expect("compile"), text);
}

#[test]
fn adr0316_i10_functions_without_parameters() {
    check_file!("functions");
}

#[test]
fn adr0316_i12_programs_without_mutation_are_unchanged() {
    let mods = compile(
        r#"case class R(a: Int, b: Int)
object Main {
  def go(r: R, n: Int): Int = if (n == 0) r.a else go(R(r.a + r.b, r.b), n - 1)
  def main(args: Array[String]): Unit = println(go(R(0, 2), 5))
}
"#,
    )
    .expect("compile");
    let main = &mods[0].funcs;
    let text = format!("{main:?}");
    for op in [PrimOp::RefNew, PrimOp::RefGet, PrimOp::RefSet] {
        assert!(!text.contains(&format!("{op:?}")), "{text}");
    }
    assert!(main.iter().all(|f| !f.name.ends_with("make")), "{text}");
    // The function as it was at `bf419a3d`, before ADR 0316 came to this frontend.
    let go = main
        .iter()
        .find(|f| f.name == "Main__go")
        .expect("Main__go");
    // ADR 0471 added the integer kinds to the operations later.
    let body = format!("{:#?}\n", go.body);
    let lines = body.split_inclusive('\n');
    assert_eq!(
        lines
            .filter(|l| l.trim() != "kind: Unresolved,")
            .collect::<String>(),
        include_str!("adr0316/unchanged.ir")
    );
    assert_e2e_without_and_with_optimization(&mods, "10\n");
}
