//! Round 4 regression tests for Scala 3 stdlib/JDK cluster hits.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile_files(files: &[(&str, &str)]) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    let inputs: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs).expect("compile")
}

fn compile_files_err(files: &[(&str, &str)]) -> String {
    let inputs: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs).expect_err("expected compile error")
}

#[test]
fn private_qualifier_visible_in_scope_and_hidden_outside() {
    let seed = r#"
package org.scalacheck.rng

sealed abstract class Seed {
  def pick(i: Int): Char = Seed.Alphabet(i)
}

object Seed {
  private[scalacheck] final val Alphabet: Array[Char] = Array('A', 'B', 'C')
  private[this] val Hidden: Int = 99
  def make(): Seed = new Seed {}
}
"#;
    let main = r#"
package org.scalacheck.rng

object Probe {
  def main(args: Array[String]): Unit = {
    val s = Seed.make()
    println(s.pick(0))
    println(s.pick(2))
    println(Seed.Alphabet(1))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main), ("Seed.scala", seed)]);
    assert_e2e_without_and_with_optimization(&mods, "A\nC\nB\n");

    let outside = r#"
package other.pkg

import org.scalacheck.rng.Seed

object Probe {
  def main(args: Array[String]): Unit = {
    println(Seed.Alphabet(0))
  }
}
"#;
    let err = compile_files_err(&[("Probe.scala", outside), ("Seed.scala", seed)]);
    assert!(
        err.contains("Seed.Alphabet"),
        "expected Seed.Alphabet to be hidden outside scalacheck, got: {err}"
    );

    let hidden_this = r#"
package org.scalacheck.rng

object Probe {
  def main(args: Array[String]): Unit = {
    println(Seed.Hidden)
  }
}
"#;
    let err2 = compile_files_err(&[("Probe.scala", hidden_this), ("Seed.scala", seed)]);
    assert!(
        err2.contains("Seed.Hidden"),
        "expected private[this] Hidden to stay hidden, got: {err2}"
    );
}

#[test]
fn scala_util_not_given_reexport() {
    let compat = r#"
package fs2.compat

type NotGiven[+A] = scala.util.NotGiven[A]
val NotGiven = scala.util.NotGiven
"#;
    let main = r#"
import fs2.compat.NotGiven

object Probe {
  def check(using NotGiven[String]): String = "absent"
  def main(args: Array[String]): Unit = {
    println(check)
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main), ("NotGiven.scala", compat)]);
    assert_e2e_without_and_with_optimization(&mods, "absent\n");
}

#[test]
fn ordering_default_comparison_methods() {
    let main = r#"
trait OrderingCompat[A] extends scala.math.Ordering[A] {
  override def min[U <: A](x: U, y: U): U = if lt(x, y) then x else y
  override def max[U <: A](x: U, y: U): U = if gt(x, y) then x else y
}

object IntOrd extends OrderingCompat[Int] {
  def compare(x: Int, y: Int): Int = if x < y then -1 else if x > y then 1 else 0
}

object Probe {
  def main(args: Array[String]): Unit = {
    println(IntOrd.lt(1, 2))
    println(IntOrd.lt(2, 2))
    println(IntOrd.lteq(2, 2))
    println(IntOrd.gt(3, 2))
    println(IntOrd.gteq(2, 3))
    println(IntOrd.equiv(5, 5))
    println(IntOrd.min(4, 9))
    println(IntOrd.max(4, 9))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "true\nfalse\ntrue\ntrue\nfalse\ntrue\n4\n9\n");
}

#[test]
fn integer_parse_unsigned_int_and_errors() {
    let main = r#"
object Probe {
  def tryParse(s: String, r: Int): String =
    try Integer.parseUnsignedInt(s, r).toString
    catch { case _: NumberFormatException => "NFE" }

  def main(args: Array[String]): Unit = {
    println(Integer.parseUnsignedInt("0"))
    println(Integer.parseUnsignedInt("42"))
    println(Integer.parseUnsignedInt("+7"))
    println(Integer.parseUnsignedInt("4294967295"))
    println(java.lang.Integer.parseUnsignedInt("ff", 16))
    println(Integer.parseUnsignedInt("FF", 16).toByte.toInt)
    println(Integer.parseUnsignedInt("80000000", 16))
    println(tryParse("-1", 10))
    println(tryParse("4294967296", 10))
    println(tryParse("", 10))
    println(tryParse("+", 10))
    println(tryParse("12", 1))
    println(tryParse("12", 37))
    println(tryParse("g", 16))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "0\n42\n7\n-1\n255\n-1\n-2147483648\nNFE\nNFE\nNFE\nNFE\nNFE\nNFE\nNFE\n",
    );
}

#[test]
fn matcher_quote_replacement() {
    let main = r#"
import java.util.regex.Matcher

object Probe {
  def main(args: Array[String]): Unit = {
    println(Matcher.quoteReplacement("plain"))
    println(Matcher.quoteReplacement("$1"))
    println(java.util.regex.Matcher.quoteReplacement("a\\b$c"))
    println(Matcher.quoteReplacement(""))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "plain\n\\$1\na\\\\b\\$c\n\n");
}

#[test]
fn writer_chain_and_throwable_print_stack_trace() {
    let main = r#"
import java.io.ByteArrayOutputStream

object Probe {
  def stackTraceToString(t: Throwable): String = {
    val stream = new ByteArrayOutputStream()
    val writer = new java.io.BufferedWriter(new java.io.OutputStreamWriter(stream))
    t.printStackTrace(new java.io.PrintWriter(writer))
    writer.flush()
    stream.toString
  }

  def main(args: Array[String]): Unit = {
    val out = new ByteArrayOutputStream()
    val osw = new java.io.OutputStreamWriter(out)
    val bw = new java.io.BufferedWriter(osw)
    bw.write("café")
    bw.newLine()
    val pw = new java.io.PrintWriter(bw)
    pw.print("ok:")
    pw.println(42)
    pw.flush()
    println(out.toString)
    println(stackTraceToString(new RuntimeException("boom")))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "café\nok:42\n\nboom\n\n");
}

#[test]
fn atomic_long_operations() {
    let main = r#"
import java.util.concurrent.atomic.AtomicLong

object Probe {
  def main(args: Array[String]): Unit = {
    val a = new AtomicLong()
    val b = new AtomicLong(10L)
    println(a.get())
    println(a.incrementAndGet())
    println(a.getAndIncrement())
    println(a.get())
    println(b.addAndGet(5L))
    println(b.getAndAdd(-3L))
    println(b.decrementAndGet())
    println(b.compareAndSet(10L, 99L))
    println(b.compareAndSet(11L, 99L))
    println(b.getAndSet(7L))
    println(b.toString)
    b.set(42L)
    println(b.longValue())
    println(b.intValue())
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "0\n1\n1\n2\n15\n15\n11\nfalse\ntrue\n99\n7\n42\n42\n",
    );
}

#[test]
fn long_rotate_left() {
    let main = r#"
import java.lang.Long.rotateLeft

object Probe {
  def main(args: Array[String]): Unit = {
    println(rotateLeft(1L, 0))
    println(rotateLeft(1L, 7))
    println(rotateLeft(Long.MinValue, 1))
    println(java.lang.Long.rotateLeft(1L, -1))
    println(rotateLeft(3L, 64))
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(&mods, "1\n128\n1\n-9223372036854775808\n3\n");
}

#[test]
fn byte_buffer_wrap_get_long() {
    let main = r#"
import java.nio.ByteBuffer

object Probe {
  def main(args: Array[String]): Unit = {
    val bytes = Array[Byte](0, 0, 0, 0, 0, 0, 1, 2)
    val bb = ByteBuffer.wrap(bytes)
    println(bb.remaining())
    println(bb.getLong())
    println(bb.position())
    println(bb.remaining())

    val neg = ByteBuffer.wrap(Array[Byte](0xff.toByte, 0, 0, 0, 0, 0, 0, 1))
    println(neg.getLong)

    try {
      ByteBuffer.wrap(Array[Byte](1, 2, 3)).getLong()
      println("unreachable")
    } catch {
      case _: IndexOutOfBoundsException => println("underflow")
    }
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "8\n258\n8\n0\n-72057594037927935\nunderflow\n",
    );
}
