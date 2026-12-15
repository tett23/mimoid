//! ADR 0063: Scala 3 functions with several parameter lists, and block arguments.

use mimoid_lang_common::cli::{ModuleFrontend, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::peghs::CstNode;
use mimoid_scala3::lower::{FRONTEND, parse};
use std::path::Path;

fn compile(src: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("M.scala"), src)])
}

#[test]
fn adr0063_i2_scala3_all_parameter_lists_make_one_call() {
    let src = "object Main:
  def f(x: Int)(g: Int => Int): Int = g(x)
  def main(args: Array[String]): Unit =
    println(f(41) { y => y + 1 })
    println(f(41)(y => y + 1))
";
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n42\n");
}

#[test]
fn adr0063_i2_scala3_some_parameter_lists_make_a_function_value() {
    let src = "object Main:
  def f(x: Int)(g: Int => Int): Int = g(x)
  def main(args: Array[String]): Unit =
    val h = f(41)
    println(h(y => y + 1))
";
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

/// Add a node of a kind the lowering does not know to every argument list.
fn add_unknown_argument(n: &mut CstNode) {
    if n.kind == "ArgumentExprs" {
        let span = n.span;
        n.children = vec![CstNode {
            is_token: false,
            kind: "Mystery".to_owned(),
            label: None,
            text: String::new(),
            span,
            children: Vec::new(),
        }];
    }
    n.children.iter_mut().for_each(add_unknown_argument);
}

const WITH_UNKNOWN_ARGUMENT: ModuleFrontend = ModuleFrontend {
    parse: |src| {
        let mut cst = parse(&src.text)?;
        add_unknown_argument(&mut cst);
        Ok(cst)
    },
    ..FRONTEND
};

#[test]
fn adr0063_i4_scala3_unknown_node_in_an_argument_list_is_unsupported_expression() {
    let src = "object Main:
  def main(args: Array[String]): Unit =
    println(1)
";
    let err = compile_program(&WITH_UNKNOWN_ARGUMENT, &[(Path::new("M.scala"), src)])
        .expect_err("an unknown node must not be skipped");
    assert_eq!(err, "M.scala:3:12: unsupported expression `Mystery`");
}

#[test]
fn adr0063_i2_scala3_parameter_lists_of_a_def_in_another_file() {
    let main = "object Main:
  def main(args: Array[String]): Unit =
    val g = A.f(1)
    val h = g(2)
    println(h(3))
    val k = A.f(1)(2)
    println(k(4))
    println(A.f(4)(5)(6))
";
    let lib = "object A:
  def f(x: Int)(y: Int)(z: Int): Int = x * 100 + y * 10 + z
";
    let mods = compile_program(
        &FRONTEND,
        &[(Path::new("Main.scala"), main), (Path::new("A.scala"), lib)],
    )
    .expect("compile");
    assert_e2e_wasm_and_native(&mods, "123\n124\n456\n");
}

#[test]
fn adr0063_i2_scala3_parameter_lists_of_a_local_def() {
    let src = "object Main:
  def main(args: Array[String]): Unit =
    def l(a: Int)(b: Int)(c: Int): Int = a * 100 + b * 10 + c
    val p = l(1)
    val q = p(2)
    println(q(3))
    println(l(4)(5)(6))
";
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "123\n456\n");
}

#[test]
fn adr0063_i2_scala3_parameter_lists_with_explicit_type_args() {
    let src = "object Main:
  def f[A](x: Int)(g: Int => Int): Int = g(x)
  def main(args: Array[String]): Unit =
    def l[A](x: Int)(g: Int => Int): Int = g(x)
    val h = f[Int](41)
    println(f[Int](41)(y => y + 1))
    println(h(y => y + 1))
    println(l[Int](41)(y => y + 1))
";
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n42\n42\n");
}
