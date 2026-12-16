//! ADR 0072: Embedded pure Scala 3 standard library (`languages/scala3/lib/`),
//! `InterpolatedString`, pure-JDK allowlist, and explicit JDK/macro boundary errors.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile_all(
    inputs: &[(&str, &str)],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let paths: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &paths)
}

fn assert_prints(inputs: &[(&str, &str)], expected: &str) {
    let mods = compile_all(inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0072_i1_list_map_head_option_and_get_or_else() {
    let src = r#"object Main {
  def main(args: Array[String]): Unit = {
    val xs = List(1, 2, 3).map(_ + 10)
    println(xs.headOption.getOrElse(0))
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "11\n");
}

#[test]
fn adr0072_i1_either_try_predef_and_math() {
    let src = r#"import scala.util.{Success, Try}

object Main {
  def main(args: Array[String]): Unit = {
    val e: Either[String, Int] = Right(40)
    println(e.map(_ + 2).getOrElse(0))
    val t: Try[Int] = Success(40)
    println(t.map(_ + 2).getOrElse(0))
    println(scala.math.max(10, identity(42)))
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n42\n42\n");
}

#[test]
fn adr0072_i2_input_module_overrides_embedded_stdlib() {
    let override_math = r#"package scala
object math {
  def abs(x: Int): Int = 99
}
"#;
    let main_src = r#"object Main {
  def main(args: Array[String]): Unit =
    println(scala.math.abs(1))
}
"#;
    assert_prints(
        &[
            ("Main.scala", main_src),
            ("MathOverride.scala", override_math),
        ],
        "99\n",
    );
}

#[test]
fn adr0072_i3_interpolated_string_and_pure_jdk_math() {
    let src = r#"object Main {
  def main(args: Array[String]): Unit = {
    val x = 42
    println(s"v=$x")
    println(s"sum=${x + 1}, $$ok")
    println(java.lang.Math.max(10, 42))
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "v=42\nsum=43, $ok\n42\n");
}

#[test]
fn adr0072_i4_unsupported_jdk_symbol_errors() {
    let src_digest = r#"import java.security.MessageDigest
object Main {
  def main(args: Array[String]): Unit =
    println(MessageDigest.getInstance("MD5"))
}
"#;
    let err1 = compile_all(&[("Main.scala", src_digest)]).expect_err("must reject MessageDigest");
    assert!(
        err1.contains("Main.scala:4:") && err1.contains("unsupported stdlib or jdk symbol"),
        "got: {err1}"
    );

    let src_tree = r#"import java.util.TreeMap
object Main {
  def main(args: Array[String]): Unit = {
    val m = new TreeMap()
    println(m)
  }
}
"#;
    let err2 = compile_all(&[("Main.scala", src_tree)]).expect_err("must reject TreeMap");
    assert!(
        err2.contains("Main.scala:4:") && err2.contains("unsupported stdlib or jdk symbol"),
        "got: {err2}"
    );
}

#[test]
fn adr0072_i5_unsupported_macro_construct_errors() {
    let src_quote = r#"import scala.quoted.*
def m(using Quotes): Expr[Int] = '{ 42 }
object Main {
  def main(args: Array[String]): Unit = println(1)
}
"#;
    let err1 = compile_all(&[("Main.scala", src_quote)]).expect_err("must reject quote");
    assert!(
        err1.contains("Main.scala:2:") && err1.contains("unsupported macro construct"),
        "got: {err1}"
    );

    let src_splice = r#"import scala.quoted.*
def m(x: Expr[Int])(using Quotes): Int = ${ x }
object Main {
  def main(args: Array[String]): Unit = println(1)
}
"#;
    let err2 = compile_all(&[("Main.scala", src_splice)]).expect_err("must reject splice");
    assert!(
        err2.contains("Main.scala:2:") && err2.contains("unsupported macro construct"),
        "got: {err2}"
    );
}
