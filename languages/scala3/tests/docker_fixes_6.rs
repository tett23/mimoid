//! Round 6 regression tests for Scala 3 regex, constructor defaults, and `unapply` extractors.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile_files(files: &[(&str, &str)]) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    let inputs: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs).expect("compile")
}

fn compile_err(src: &str) -> String {
    let inputs = [(Path::new("Main.scala"), src)];
    compile_program(&FRONTEND, &inputs).expect_err("expected compile error")
}

#[test]
fn circe_renaming_pattern_matcher_and_case_helpers() {
    let renaming = r#"
package io.circe.derivation

import java.util.regex.Pattern

object renaming:
  private val basePattern: Pattern = Pattern.compile("([A-Z]+)([A-Z][a-z])")
  private val swapPattern: Pattern = Pattern.compile("([a-z\\d])([A-Z])")

  val snakeCase: String => String = { s =>
    val partial = basePattern.matcher(s).replaceAll("$1_$2")
    swapPattern.matcher(partial).replaceAll("$1_$2").toLowerCase
  }

  val screamingSnakeCase: String => String = { s =>
    val partial = basePattern.matcher(s).replaceAll("$1_$2")
    swapPattern.matcher(partial).replaceAll("$1_$2").toUpperCase
  }

  val kebabCase: String => String = { s =>
    val partial = basePattern.matcher(s).replaceAll("$1-$2")
    swapPattern.matcher(partial).replaceAll("$1-$2").toLowerCase
  }

  val pascalCase: String => String = { s =>
    s"${s.charAt(0).toUpper}${s.substring(1)}"
  }
"#;
    let main = r#"
import io.circe.derivation.renaming
import java.util.regex.Pattern

object Main {
  def main(args: Array[String]): Unit = {
    println(renaming.snakeCase("HTTPServer"))
    println(renaming.snakeCase("fooBarBaz"))
    println(renaming.snakeCase("XMLHttpRequest2Test"))
    println(renaming.screamingSnakeCase("fooBar"))
    println(renaming.kebabCase("XMLHttpRequest"))
    println(renaming.pascalCase("hello"))
    println(Pattern.compile("\\d+").matcher("abc123def").find())
    println(Pattern.compile("\\d+").matcher("abc123def").matches())
    println("3.14".matches("[0987654321]+\\.?[0987654321]*"))
    println("3.x".matches("[0987654321]+\\.?[0987654321]*"))
    println('A'.toLower)
    println('7'.isDigit)
    println('x'.isDigit)
  }
}
"#;
    let mods = compile_files(&[("Main.scala", main), ("renaming.scala", renaming)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "http_server\nfoo_bar_baz\nxml_http_request2_test\nFOO_BAR\nxml-http-request\nHello\ntrue\nfalse\ntrue\nfalse\na\ntrue\nfalse\n",
    );
}

#[test]
fn pattern_compile_rejects_dynamic_and_unsupported_syntax() {
    let dynamic = r#"
import java.util.regex.Pattern
object Main {
  def main(args: Array[String]): Unit = {
    val p = "a+"
    println(Pattern.compile(p).matcher("aaa").matches())
  }
}
"#;
    assert!(compile_err(dynamic).contains("dynamic pattern"));

    let lazy_q = r#"
import java.util.regex.Pattern
object Main {
  def main(args: Array[String]): Unit = {
    println(Pattern.compile("a+?").matcher("aaa").find())
  }
}
"#;
    assert!(compile_err(lazy_q).contains("lazy quantifier"));

    let non_capturing = r#"
import java.util.regex.Pattern
object Main {
  def main(args: Array[String]): Unit = {
    println(Pattern.compile("(?:a|b)").matcher("a").matches())
  }
}
"#;
    assert!(compile_err(non_capturing).contains("(?...)"));
}

#[test]
fn constructor_default_arguments_and_map_empty() {
    let src = r#"
package demo

class OptMap(private val opts: Map[String, Int] = Map.empty) {
  def isEmpty: Boolean = opts.isEmpty
  def getOrZero(k: String): Int = opts.get(k) match {
    case Some(v) => v
    case None => 0
  }
}

class Pair(val a: Int, val b: Int = a + 10)

object Main {
  def main(args: Array[String]): Unit = {
    val m0 = new OptMap()
    val m1 = new OptMap(Map("x" -> 7))
    println(m0.isEmpty)
    println(m0.getOrZero("x"))
    println(m1.isEmpty)
    println(m1.getOrZero("x"))
    val p0 = new Pair(5)
    val p1 = new Pair(5, 99)
    println(p0.a + ":" + p0.b)
    println(p1.a + ":" + p1.b)
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    assert_e2e_without_and_with_optimization(&mods, "true\n0\nfalse\n7\n5:15\n5:99\n");
}

#[test]
fn refined_opaque_type_and_value_unapply_extractors() {
    let refined = r#"
package eu.timepit.refined.api

infix opaque type Refined[T, P] = T

object Refined {
  def unsafeApply[T, P](t: T): Refined[T, P] = t
  def unapply[T, P](r: Refined[T, P]): Some[T] = Some(r)
  extension [T, P](r: Refined[T, P]) {
    def value: T = r
  }
}
"#;
    let main = r#"
import eu.timepit.refined.api.Refined

object Even {
  def unapply(n: Int): Option[Int] =
    if n % 2 == 0 then Some(n / 2) else None
}

object Main {
  def describe(n: Int): String = n match {
    case Even(h) if h > 5 => "big-even:" + h
    case Even(h) => "even:" + h
    case x => "odd:" + x
  }

  def main(args: Array[String]): Unit = {
    val r: Refined[Int, String] = Refined.unsafeApply(42)
    println(r.value)
    r match {
      case Refined(v) => println("unapply:" + v)
    }
    val s: Refined[String, Int] = Refined.unsafeApply("ok")
    println(s.value)
    println(describe(14))
    println(describe(4))
    println(describe(3))
  }
}
"#;
    let mods = compile_files(&[("Main.scala", main), ("Refined.scala", refined)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "42\nunapply:42\nok\nbig-even:7\neven:2\nodd:3\n",
    );
}
