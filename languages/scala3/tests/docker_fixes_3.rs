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

#[test]
fn import_file_separator_char_direct_member() {
    let main = r#"
import java.io.File.separatorChar

object Probe {
  def sanitizePath(path: String): String =
    if (path.isEmpty) path
    else if (path.last != separatorChar) path + separatorChar
    else path

  def main(args: Array[String]): Unit = {
    println(separatorChar)
    println(sanitizePath(""))
    println(sanitizePath("a/b"))
    println(sanitizePath("a/b/"))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "/\n\na/b/\na/b/\n");
}

#[test]
fn typed_pattern_interrupt_throwables() {
    let main = r#"
import java.nio.channels.ClosedByInterruptException

object Probe {
  def isInterrupt(t: Throwable): Boolean = t match {
    case _: InterruptedException => true
    case _: ClosedByInterruptException => true
    case _ => false
  }

  def main(args: Array[String]): Unit = {
    println(isInterrupt(new InterruptedException("stop")))
    println(isInterrupt(new ClosedByInterruptException()))
    println(isInterrupt(new RuntimeException("other")))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "true\ntrue\nfalse\n");
}

#[test]
fn typed_pattern_some_nested_trait() {
    let main = r#"
trait CmdLineParser {
  sealed trait Opt[+T]
  trait Flag extends Opt[Unit]
  case class StrOpt(name: String) extends Opt[String]

  val helpFlag: Opt[Unit] = new Flag {}
  val nameOpt: Opt[String] = StrOpt("name")

  def getOpt(s: String): Option[Opt[Any]] = s match {
    case "help" => Some(helpFlag)
    case "name" => Some(nameOpt)
    case _ => None
  }

  def parse(args: List[String]): String = args match {
    case a1 :: a2 :: as => getOpt(a1) match {
      case Some(o: Flag) => "flag:" + a2 + "," + parse(as)
      case Some(o: StrOpt) => "str:" + o.name + "=" + a2 + "," + parse(as)
      case _ => "unknown:" + a1
    }
    case _ => "done"
  }
}

object Parser extends CmdLineParser

object Probe {
  def main(args: Array[String]): Unit = {
    println(Parser.parse(List("help", "1", "name", "alice")))
    println(Parser.parse(List("other", "x")))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "flag:1,str:name=alice,done\nunknown:other\n");
}

#[test]
fn option_apply_null_and_values() {
    let main = r#"
case class Box(x: Int)

object Probe {
  def main(args: Array[String]): Unit = {
    val sNull: String = null
    val bNull: Box = null
    println(Option("hi"))
    println(Option(sNull))
    println(Option(null))
    println(scala.Option(Box(7)))
    println(Option.apply(bNull))
    println(Option(0))
    println(Option(false))
    println(Option(0.0))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "Some(hi)\nNone\nNone\nSome(Box(7))\nNone\nSome(0)\nSome(false)\nSome(0.0)\n",
    );
}

#[test]
fn arrow_assoc_builds_tuple2() {
    let main = r#"
object Probe {
  def main(args: Array[String]): Unit = {
    val p1 = "k" -> 42
    val p2 = "opt" -> Option("v")
    println(p1)
    println(p1._1)
    println(p1._2)
    println(p2)
    println(p2._1)
    println(p2._2)
    println(1 -> "a" -> true)
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "(k,42)\nk\n42\n(opt,Some(v))\nopt\nSome(v)\n((1,a),true)\n",
    );
}

#[test]
fn list_append_operator_colon_plus() {
    let main = r#"
object Probe {
  def main(args: Array[String]): Unit = {
    val xs: List[String] = Nil
    val ys = xs :+ "a" :+ "b"
    println(ys.mkString(","))
    println((List(1, 2) :+ 3).mkString("-"))
    println(List("x").:+("y").mkString(":"))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "a,b\n1-2-3\nx:y\n");
}

#[test]
fn cmdline_parser_nested_optmap_overloaded_apply_links_cleanly() {
    let parser = r#"
package org.scalacheck.util

trait CmdLineParser {
  sealed trait Opt[+T]
  trait Flag extends Opt[Unit]
  trait IntOpt extends Opt[Int]

  class OptMap(val flagVal: Boolean, val intVal: Int) {
    def apply(opt: Flag): Boolean = flagVal
    def apply(opt: IntOpt): Int = intVal
    def apply[T](opt: Opt[T], default: T): T = default
  }

  case class OptMapCase(val flagVal: Boolean, val intVal: Int) {
    def apply(opt: Flag): Boolean = flagVal
    def apply(opt: IntOpt): Int = intVal
  }
}
"#;
    let main = r#"
import org.scalacheck.util.CmdLineParser

object DummyMain {
  def main(args: Array[String]): Unit = {
    println("linked")
  }
}
"#;
    let mods = compile_files(&[("DummyMain.scala", main), ("CmdLineParser.scala", parser)]);
    assert_e2e_without_and_with_optimization(&mods, "linked\n");
}

#[test]
fn method_get_with_one_arg_does_not_dispatch_to_zero_arg_try_get() {
    let main = r#"
class SimpleMap(val k: String, val v: String) {
  def get(key: String): Option[String] =
    if key == k then Some(v) else None
}

object Probe {
  def lookup(m: SimpleMap, key: String): String = m.get(key) match {
    case Some(x) => x
    case None => "missing"
  }

  def main(args: Array[String]): Unit = {
    val m = new SimpleMap("a", "alpha")
    println(lookup(m, "a"))
    println(lookup(m, "b"))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "alpha\nmissing\n");
}

#[test]
fn local_recursive_def_capturing_this_called_from_closure() {
    let main = r#"
trait Runner {
  def lookup(s: String): Option[Int] =
    if s == "1" then Some(10) else if s == "2" then Some(20) else None

  def run(items: List[String]): Int = {
    def parse(xs: List[String], acc: Int, skipped: List[String]): Int = xs match {
      case Nil => acc + skipped.length
      case a1 :: a2 :: rest =>
        lookup(a1).map(v => parse(rest, acc + v + a2.length, skipped))
          .getOrElse(parse(a2 :: rest, acc, skipped :+ a1))
      case a1 :: rest =>
        parse(rest, acc, skipped :+ a1)
    }
    parse(items, 0, Nil)
  }
}

object Impl extends Runner

object Probe {
  def main(args: Array[String]): Unit = {
    println(Impl.run(List("1", "hi", "x", "2", "bye")))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "36\n");
}
