//! ADR 0258: negative and huge lengths of `new Array`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_in_limited_memory, assert_e2e_runs_out_of_memory};
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)]).expect("compile Scala")
}

/// `case e: NegativeArraySizeException` matched every exception. It is an error until ADR 0305
/// tests the class (ADR 0307), so `size` catches `Throwable`.
#[test]
fn adr0258_i5_negative_and_huge_lengths() {
    let caught = compile(
        r#"object Main:
  def size(n: Int): Int =
    try new Array[Int](n).length
    catch case e: Throwable => -100

  def message(n: Int): String =
    try
      val a = new Array[Int](n)
      "none"
    catch case e: Throwable => e.getMessage

  def main(args: Array[String]): Unit =
    println(size(0))
    println(size(3))
    println(size(-1))
    println(message(3).length)
    println(message(-1).length)
    println(message(-12345).length)
"#,
    );
    // The messages are "-1" and "-12345"; `println` does not know that they are strings.
    assert_e2e_in_limited_memory(&caught, "0\n3\n-100\n4\n2\n6\n");
    let huge = compile(
        r#"object Main:
  def size(n: Int): Int = try new Array[Int](n).length catch case e: Throwable => -100

  def main(args: Array[String]): Unit =
    println("start")
    println(size(1152921504606846976))
"#,
    );
    assert_e2e_runs_out_of_memory(&huge, "start\n");
}
