//! ADR 0070: Scala 3 classes, traits, anonymous classes, object inheritance,
//! `val`/`var`/`lazy val`/pattern `PatDef`, and body-bearing `enum`.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_without_and_with_optimization,
};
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
fn adr0070_i1_i2_class_ctor_param_and_method() {
    let src = r#"class C(x: Int) {
  def get: Int = x
}

object Main {
  def main(args: Array[String]): Unit =
    println((new C(42)).get)
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

#[test]
fn adr0070_i1_i3_trait_override_and_super_call() {
    let src = r#"trait A {
  def f: Int = 1
}

class B extends A {
  override def f: Int = super.f + 41
}

object Main {
  def main(args: Array[String]): Unit = {
    val a: A = new B
    println(a.f)
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

#[test]
fn adr0070_i3_trait_linearization_right_wins() {
    let src = r#"trait Base {
  def x: Int
}

trait L extends Base {
  def x: Int = 1
}

trait R extends Base {
  override def x: Int = 42
}

class D extends L with R

object Main {
  def main(args: Array[String]): Unit =
    println((new D).x)
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

#[test]
fn adr0070_i2_anonymous_class_overrides_trait_method() {
    let src = r#"trait Base {
  def x: Int
}

object Main {
  def main(args: Array[String]): Unit = {
    val o = new Base {
      def x: Int = 42
    }
    println(o.x)
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

#[test]
fn adr0070_i4_object_extends_trait_and_inherits_method() {
    let src = r#"trait T {
  def f(x: Int): Int = x + 1
}

object O extends T

object Main {
  def main(args: Array[String]): Unit =
    println(O.f(41))
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

#[test]
fn adr0070_i5_object_val_evaluated_once_and_var_mutable() {
    let src = r#"object O {
  var c = 0
  val v = {
    c += 1
    40
  }
  def f: Int = v + c
}

object Main {
  def main(args: Array[String]): Unit =
    println(O.f + O.f - 40)
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

/// Closures, and functions that become closures, read and write `val` and `var` in the arguments
/// of `println`. The expected lines are the output of Scala 3.5.0.
#[test]
fn adr0070_i5_closures_read_and_write_the_values() {
    let mods = compile_all(&[("Main.scala", include_str!("adr0070/closures.scala"))]);
    let expected = include_str!("adr0070/closures.out");
    assert_e2e_without_and_with_optimization(&mods.expect("compile"), expected);
}

#[test]
fn adr0070_i6_lazy_val_evaluated_once_on_demand() {
    let src = r#"object O {
  var n = 0
  lazy val x = {
    n += 1
    42
  }
  def f: Int = x + x - x
}

object Main {
  def main(args: Array[String]): Unit = {
    println(O.f)
    println(O.n)
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n1\n");
}

#[test]
fn adr0070_i7_patdef_tuple_and_multi_ids() {
    let src = r#"val (a, b) = (40, 2)
val x, y = 1

object Main {
  def main(args: Array[String]): Unit = {
    val (p, q) = (20, 22)
    val u, v = 0
    println(a + b + u)
    println(p + q + v)
  }
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n42\n");
}

#[test]
fn adr0070_i8_enum_with_body_methods() {
    let src = r#"enum E {
  case A, B
  def code: Int = this match {
    case A => 40
    case B => 2
  }
}

object Main {
  def main(args: Array[String]): Unit =
    println(E.A.code + E.B.code)
}
"#;
    assert_prints(&[("Main.scala", src)], "42\n");
}

#[test]
fn adr0070_i1_i5_cross_file_class_inheritance_and_var_field() {
    let lib = r#"class Counter(start: Int) {
  var count: Int = start
  def inc(by: Int): Unit = {
    count = count + by
  }
  def value: Int = count
}
"#;
    let main = r#"class StepCounter(base: Int) extends Counter(base * 2) {
  override def value: Int = super.value + 2
}

object Main {
  def main(args: Array[String]): Unit = {
    val c = new StepCounter(10)
    c.inc(20)
    println(c.value)
  }
}
"#;
    assert_prints(&[("Main.scala", main), ("Counter.scala", lib)], "42\n");
}
