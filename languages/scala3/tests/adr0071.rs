//! ADR 0071: Scala 3 `given`/`using`, `implicit`, context bounds, `extension`,
//! `implicit class`, placeholder lambdas `_`, SAM conversion, `NotGiven`, and overloads.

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
fn adr0071_i1_given_using_context_bound_and_summon() {
    let src = r#"trait Ord[A] {
  def cmp(x: A, y: A): Int
}

given Ord[Int] with {
  def cmp(x: Int, y: Int): Int = x - y
}

def max[A: Ord](a: A, b: A): A =
  if summon[Ord[A]].cmp(a, b) >= 0 then a else b

object Main {
  def main(args: Array[String]): Unit =
    println(max(10, 42))
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

#[test]
fn adr0071_i2_conditional_given_derives_nested_typeclass() {
    let src = r#"trait Ord[A] {
  def cmp(x: A, y: A): Int
}

given Ord[Int] with {
  def cmp(x: Int, y: Int): Int = x - y
}

case class Box[A](v: A)

given [A](using o: Ord[A]): Ord[Box[A]] with {
  def cmp(x: Box[A], y: Box[A]): Int = o.cmp(x.v, y.v)
}

object Main {
  def main(args: Array[String]): Unit =
    println(summon[Ord[Box[Int]]].cmp(Box(43), Box(1)))
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

#[test]
fn adr0071_i3_ambiguous_given_and_missing_implicit_errors() {
    let ambig = r#"trait Ord[A] {
  def cmp(x: A, y: A): Int
}

given a: Ord[Int] with {
  def cmp(x: Int, y: Int): Int = x - y
}

given b: Ord[Int] with {
  def cmp(x: Int, y: Int): Int = y - x
}

object Main {
  def main(args: Array[String]): Unit =
    println(summon[Ord[Int]].cmp(1, 2))
}
"#;
    let err1 = compile_all(&[("Main.scala", ambig)]).expect_err("must reject ambiguous given");
    assert!(
        err1.contains("ambiguous given") || err1.contains("ambiguous implicit"),
        "got: {err1}"
    );

    let missing = r#"trait Ord[A] {
  def cmp(x: A, y: A): Int
}

object Main {
  def main(args: Array[String]): Unit =
    println(summon[Ord[String]].cmp("a", "b"))
}
"#;
    let err2 = compile_all(&[("Main.scala", missing)]).expect_err("must reject missing implicit");
    assert!(err2.contains("no implicit instance"), "got: {err2}");
}

#[test]
fn adr0071_i4_extension_method_and_implicit_class() {
    let src = r#"extension (x: Int)
  def plusOne: Int = x + 1

implicit class RichInt(x: Int) {
  def mul2: Int = x * 2
}

object Main {
  def main(args: Array[String]): Unit = {
    println(41.plusOne)
    println(21.mul2)
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n42\n");
}

#[test]
fn adr0071_i5_placeholder_lambda_expressions() {
    let src = r#"case class Pair(x: Int, y: Int)

def apply1(f: Int => Int): Int = f(41)
def apply2(f: (Int, Int) => Int): Int = f(40, 2)
def getX(f: Pair => Int): Int = f(Pair(42, 0))

object Main {
  def main(args: Array[String]): Unit = {
    println(apply1(_ + 1))
    println(apply2(_ + _))
    println(getX(_.x))
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n42\n42\n");
}

#[test]
fn adr0071_i5_i6_sam_conversion_with_placeholder_and_lambda() {
    let src = r#"trait Comb {
  def comb(a: Int, b: Int): Int
}

def inst(c: Comb): Int = c.comb(40, 2)

object Main {
  def main(args: Array[String]): Unit = {
    println(inst(_ + _))
    println(inst((a, b) => a + b))
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n42\n");
}

#[test]
fn adr0071_i7_not_given_resolution_and_failure() {
    let ok_src = r#"given Int = 1
def f(using scala.util.NotGiven[String]): Int = 42

object Main {
  def main(args: Array[String]): Unit =
    println(f)
}
"#;
    assert_prints(&[("Main.scala", ok_src)], "42\n");

    let fail_src = r#"given String = "a"
def f(using scala.util.NotGiven[String]): Int = 42

object Main {
  def main(args: Array[String]): Unit =
    println(f)
}
"#;
    let err =
        compile_all(&[("Main.scala", fail_src)]).expect_err("NotGiven must fail when given exists");
    assert!(err.contains("no implicit instance"), "got: {err}");
}

#[test]
fn adr0071_i1_companion_implicit_scope_and_implicit_val_def() {
    let src = r#"trait Monoid[A] {
  def combine(x: A, y: A): A
}

object Monoid {
  implicit val intMonoid: Monoid[Int] = new Monoid[Int] {
    def combine(x: Int, y: Int): Int = x + y
  }
}

def add[A](a: A, b: A)(implicit m: Monoid[A]): A = m.combine(a, b)

object Main {
  def main(args: Array[String]): Unit =
    println(add(40, 2))
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

/// `_` as an argument belongs to the call around it, and `_` in a larger argument to the argument.
#[test]
fn adr0071_i5_the_nearest_expression_around_a_placeholder_is_the_function() {
    let source = include_str!("adr0071/sections.scala");
    assert_prints(
        &[("Main.scala", source)],
        include_str!("adr0071/sections.out"),
    );
}
