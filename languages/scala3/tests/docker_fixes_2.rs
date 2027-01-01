//! Round 2 regression tests for Scala 3 issues exposed by Docker `scalac 3.3.4` comparisons.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile_files(files: &[(&str, &str)]) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    let inputs: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs).expect("compile")
}

#[test]
fn cross_file_anonymous_callable_and_runnable_dispatch() {
    let thread_ops = r#"
package com.twitter.conversions

import java.util.concurrent.Callable
import scala.language.implicitConversions

object ThreadOps {
  implicit def makeRunnable(f: => Unit): Runnable = new Runnable() {
    def run(): Unit = f
  }

  implicit def makeCallable[T](f: => T): Callable[T] = new Callable[T]() {
    def call(): T = f
  }
}
"#;
    let main = r#"
import com.twitter.conversions.ThreadOps

object Probe {
  def main(args: Array[String]): Unit = {
    val c = ThreadOps.makeCallable(20 + 22)
    println(c.call())
    var x = 1
    val r = ThreadOps.makeRunnable { x = 7 }
    r.run()
    println(x)
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main), ("ThreadOps.scala", thread_ops)]);
    assert_e2e_without_and_with_optimization(&mods, "42\n7\n");
}

#[test]
fn string_to_upper_case_and_enum_setting_transform() {
    let enum_setting = r#"
package sangria.macros.derive

sealed trait DeriveEnumSetting
case class EnumTypeName(name: String) extends DeriveEnumSetting
case class EnumTypeDescription(description: String) extends DeriveEnumSetting
case object UppercaseValues extends DeriveEnumSetting
case class DeprecateValue(value: String, deprecationReason: String) extends DeriveEnumSetting
case class RenameValue(value: String, graphqlName: String) extends DeriveEnumSetting
case class TransformValueNames(transformer: String => String) extends DeriveEnumSetting
"#;
    let main = r#"
import sangria.macros.derive.*

object Probe {
  def show(s: DeriveEnumSetting): String = s match {
    case EnumTypeName(n) => "name:" + n
    case EnumTypeDescription(d) => "desc:" + d
    case UppercaseValues => "upper"
    case DeprecateValue(v, r) => "dep:" + v + ":" + r
    case RenameValue(v, g) => "ren:" + v + "->" + g
    case TransformValueNames(f) => "tx:" + f("abc")
    case _ => "other"
  }

  def main(args: Array[String]): Unit = {
    println(show(EnumTypeName("Color")))
    println(show(EnumTypeDescription("Colors")))
    println(show(UppercaseValues))
    println(show(DeprecateValue("OLD", "use NEW")))
    println(show(RenameValue("foo", "FOO")))
    println(show(TransformValueNames(_.toUpperCase)))
    println("Ab1-z".toUpperCase())
    println("".toUpperCase)
    println("ALREADY".toUpperCase)
  }
}
"#;
    let mods = compile_files(&[
        ("Probe.scala", main),
        ("DeriveEnumSetting.scala", enum_setting),
    ]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "name:Color\ndesc:Colors\nupper\ndep:OLD:use NEW\nren:foo->FOO\ntx:ABC\nAB1-Z\n\nALREADY\n",
    );
}

#[test]
fn cross_file_bytes_part_members_with_explicit_content_type() {
    let uploadables = r#"
package org.scalatra.test

abstract class Uploadable {
  def content: Array[Byte]
  def fileName: String
  def contentType: String
  def contentLength: Long
}

case class BytesPart(fileName: String, content: Array[Byte], contentType: String = "application/octet-stream")
    extends Uploadable {
  def contentLength = content.length.toLong
}
"#;
    let main = r#"
import org.scalatra.test.BytesPart

object Probe {
  def main(args: Array[String]): Unit = {
    val b = BytesPart("hi.txt", Array[Byte](1, 2, 3, 4), "application/octet-stream")
    println(b.fileName)
    println(b.contentType)
    println(b.contentLength)
  }
}
"#;
    let mods = compile_files(&[("Probe.scala", main), ("uploadables.scala", uploadables)]);
    assert_e2e_without_and_with_optimization(&mods, "hi.txt\napplication/octet-stream\n4\n");
}
