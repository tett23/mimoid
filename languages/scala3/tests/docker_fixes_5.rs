//! Round 5 regression tests for Scala 3 stdlib/JDK/syntax cluster hits.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile_files(files: &[(&str, &str)]) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    let inputs: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs).expect("compile")
}

#[test]
fn wrapped_mutable_map_base_probe_runs() {
    let base = r#"
package cats.kernel
package compat

import scala.collection.mutable

abstract private[kernel] class WrappedMutableMapBase[K, V](m: mutable.Map[K, V]) extends Map[K, V] with Serializable {
  def updated[V2 >: V](key: K, value: V2): Map[K, V2] = m.toMap + ((key, value))
  def removed(key: K): Map[K, V] = m.toMap - key
}
"#;
    let probe = r#"
package cats.kernel.compat

import scala.collection.mutable

class MyMap(m: mutable.Map[String, Int]) extends WrappedMutableMapBase[String, Int](m) {
  def get(key: String): Option[Int] = m.get(key)
  def iterator: Iterator[(String, Int)] = m.iterator
}

object Probe {
  def main(args: Array[String]): Unit = {
    val m = new MyMap(mutable.Map("a" -> 1, "b" -> 2))
    val m2 = m.updated("c", 3)
    println(m2.get("c"))
    println(m2.get("a"))
    val m3 = m.removed("a")
    println(m3.get("a"))
    println(m3.get("b"))
  }
}
"#;
    let mods = compile_files(&[
        ("Probe.scala", probe),
        ("WrappedMutableMapBase.scala", base),
    ]);
    assert_e2e_without_and_with_optimization(&mods, "Some(3)\nSome(1)\nNone\nSome(2)\n");
}

#[test]
fn case_class_calls_inherited_method_and_vector_concat() {
    let src = r#"
package demo

sealed abstract class Seed extends Serializable {
  protected val a: Long
  protected val b: Long
  def tag: String = "seed:" + a + ":" + b
}

object Seed {
  private case class apply(a: Long, b: Long) extends Seed {
    override def toString: String = s"""Seed("$tag")"""
  }
  def fromLongs(a: Long, b: Long): Seed = apply(a, b)
}

object Main {
  def main(args: Array[String]): Unit = {
    val s = Seed.fromLongs(7L, 9L)
    println(s.toString)
    val v = (0 until 3).map(i => i) ++ (3 until 5).map(i => i) ++ Vector(5)
    println(v.length)
    println(v(0))
    println(v(5))
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    assert_e2e_without_and_with_optimization(&mods, "Seed(\"seed:7:9\")\n6\n0\n5\n");
}

#[test]
fn raw_interpolated_string_keeps_backslash_before_double_dollar() {
    let src = r#"
object Main {
  def main(args: Array[String]): Unit = {
    val pat = raw"\$$+anon"
    println(pat)
    val x = 42
    val pat2 = raw"\$x"
    println(pat2)
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    assert_e2e_without_and_with_optimization(&mods, "\\$+anon\n\\42\n");
}

#[test]
fn array_seq_of_ref_and_compiletime_uninitialized() {
    let src = r#"
package demo

object compat {
  def toSeq[A](array: Array[A]): scala.collection.immutable.ArraySeq[A] =
    new scala.collection.immutable.ArraySeq.ofRef(array)

  def uninitialized[T]: T = new Uninitialized[T].value

  private final class Uninitialized[T] {
    var value: T = scala.compiletime.uninitialized
  }
}

object Main {
  def main(args: Array[String]): Unit = {
    val arr = Array("x", "y", "z")
    val seq = compat.toSeq(arr)
    println(seq.length)
    println(seq(0))
    println(seq(2))
    println(compat.uninitialized[Int])
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    assert_e2e_without_and_with_optimization(&mods, "3\nx\nz\n0\n");
}

#[test]
fn lazy_list_map_view_and_collection_converters() {
    let src = r#"
package demo

import scala.jdk.CollectionConverters._

object CollectionCompat {
  type LazyList[A] = scala.collection.immutable.LazyList[A]
  val LazyList = scala.collection.immutable.LazyList

  def mapValues[K, A, B](map: Map[K, A])(f: A => B): Map[K, B] =
    map.view.mapValues(f).toMap

  val CollectionConverters = scala.jdk.CollectionConverters

  def toJavaList[A](xs: List[A]): java.util.List[A] = SeqHasAsJava(xs).asJava
  def toScalaSet(s: java.util.Set[String]): Set[String] = SetHasAsScala[String](s).asScala.toSet
  def toJavaSet[A](s: Set[A]): java.util.Set[A] = SetHasAsJava(s).asJava
}

object Main {
  def main(args: Array[String]): Unit = {
    val ll = CollectionCompat.LazyList.cons(1, () => CollectionCompat.LazyList.cons(2, () => CollectionCompat.LazyList.empty))
    println(ll.head)
    println(ll.map(_ * 10).tail.head)
    val m = Map("a" -> 1, "b" -> 2)
    val m2 = CollectionCompat.mapValues(m)(_ + 10)
    m2.get("a") match {
      case Some(v) => println("Some(" + v + ")")
      case None => println("None")
    }
    m2.get("b") match {
      case Some(v) => println("Some(" + v + ")")
      case None => println("None")
    }
    m2.get("c") match {
      case Some(v) => println("Some(" + v + ")")
      case None => println("None")
    }
    val jl = CollectionCompat.toJavaList(1 :: 2 :: Nil)
    println(jl.size())
    val js = CollectionCompat.toJavaSet(Set("k1", "k2"))
    val ss = CollectionCompat.toScalaSet(js)
    println(ss.contains("k1"))
    println(ss.contains("k3"))
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "1\n20\nSome(11)\nSome(12)\nNone\n2\ntrue\nfalse\n",
    );
}

#[test]
fn try_apply_captures_success_and_failure() {
    let src = r#"
import scala.util.{Try, Success, Failure}

object Main {
  def main(args: Array[String]): Unit = {
    val ok = Try(21 * 2)
    val bad = Try {
      throw new IllegalArgumentException("boom")
      0
    }
    println(ok.getOrElse(-1))
    println(bad.isFailure)
    println(bad.getOrElse(-1))
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    assert_e2e_without_and_with_optimization(&mods, "42\ntrue\n-1\n");
}
