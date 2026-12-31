//! Round 3 regression tests for Scala 3 stdlib/JDK cluster hits.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile_files(files: &[(&str, &str)]) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    let inputs: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs).expect("compile")
}

#[test]
fn sys_error_throws_runtime_exception_and_types_as_nothing() {
    let not_nothing = r#"
package scalaz
sealed trait NotNothing[A]
object NotNothing {
  implicit def isNotNothing[A]: NotNothing[A] = new NotNothing[A] {}
  implicit def isNothingAmb1: NotNothing[Nothing] = sys.error("ambiguous NotNothing implicit was used")
}
"#;
    let main = r#"
import scala.sys.error as failWith
import scalaz.NotNothing

object Probe {
  def boom(): Nothing = scala.sys.error("direct boom")
  def boomShort(): Int = sys.error("short boom")

  def main(args: Array[String]): Unit = {
    try {
      NotNothing.isNothingAmb1
      println("unreachable")
    } catch {
      case e: RuntimeException => println(e.getMessage)
    }
    try {
      boom()
    } catch {
      case e: java.lang.RuntimeException => println(e.getMessage)
    }
    try {
      val x: Int = boomShort()
      println(x)
    } catch {
      case e: RuntimeException => println(e.getMessage)
    }
    try {
      failWith("aliased boom")
    } catch {
      case e: RuntimeException => println(e.getMessage)
    }
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main), ("NotNothing.scala", not_nothing)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "ambiguous NotNothing implicit was used\ndirect boom\nshort boom\naliased boom\n",
    );
}

#[test]
fn java_io_file_separator_char() {
    let main = r#"
import java.io.File

object Probe {
  def main(args: Array[String]): Unit = {
    println(java.io.File.separatorChar)
    println(java.io.File.separatorChar.toInt)
    println(File.separatorChar)
    println("a" + File.separatorChar + "b")
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "/\n47\n/\na/b\n");
}

#[test]
fn java_io_file_separator_char_wildcard_import() {
    let main = r#"
import java.io.*

object Probe {
  def main(args: Array[String]): Unit = {
    println(File.separatorChar)
    println(File.separatorChar.toInt)
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "/\n47\n");
}

#[test]
fn console_out_println() {
    let main = r#"
object Probe {
  def main(args: Array[String]): Unit = {
    Console.out.println("hello")
    scala.Console.out.println(42)
    Console.out.println()
    scala.Console.out.println(true)
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "hello\n42\n\ntrue\n");
}

#[test]
fn byte_array_output_stream_basic_and_growth() {
    let main = r#"
import java.io.ByteArrayOutputStream

object Probe {
  def main(args: Array[String]): Unit = {
    val out = new ByteArrayOutputStream()
    out.write(65)
    out.write(Array[Byte](66, 67))
    println(out.size)
    println(out.size())
    println(out.toString)
    println(out.toString())

    val bs = out.toByteArray
    println(bs.length)
    println(bs(0).toInt)
    println(bs(2).toInt)
    bs(0) = 90.toByte
    println(out.toString)

    out.reset()
    println(out.size)
    println(out.toByteArray().length)
    println(out.toString)

    // Exercise dynamic growth and UTF-8 decoding (2-byte é, 4-byte 😀)
    val small = new java.io.ByteArrayOutputStream(2)
    var i = 0
    while i < 10 do {
      small.write(48 + i)
      i = i + 1
    }
    small.write(Array[Byte](0xc3.toByte, 0xa9.toByte))
    small.write(Array[Byte](0xf0.toByte, 0x9f.toByte, 0x98.toByte, 0x80.toByte))
    println(small.size)
    println(small.toString)
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "3\n3\nABC\nABC\n3\n65\n67\nABC\n0\n0\n\n16\n0123456789é😀\n",
    );
}
