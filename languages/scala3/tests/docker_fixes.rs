//! Regression tests for Scala 3 bugs exposed by Docker `scalac 3.3.4` comparisons.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile_files(files: &[(&str, &str)]) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    let inputs: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs).expect("compile")
}

#[test]
fn abstract_class_string_constructor_vals_print_as_strings() {
    let defs = r#"
package sample

abstract class JoinKind(val sqlName: String)

object JoinKind {
  case object Inner extends JoinKind("inner")
  case object Left extends JoinKind("left outer")
  case object Right extends JoinKind("right outer")
  case object Zip extends JoinKind("zip")
}

sealed abstract class Err(val id: String, val message: String)

object Errs {
  object MISSING extends Err("missing_parameters", "omitted parameters")
  object CANCEL extends Err("auth_cancel", "cancelled")
}
"#;
    let main = r#"
import sample.*

object Main {
  def main(args: Array[String]): Unit = {
    val all = List(JoinKind.Inner, JoinKind.Left, JoinKind.Right, JoinKind.Zip)
    all.foreach(j => println(j.sqlName))
    println(List(JoinKind.Inner).head.sqlName)
    val errs: List[Err] = List(Errs.MISSING, Errs.CANCEL)
    errs.foreach(e => println(e.id + ":" + e.message))
  }
}
"#;
    let mods = compile_files(&[("Main.scala", main), ("Defs.scala", defs)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "inner\nleft outer\nright outer\nzip\ninner\nmissing_parameters:omitted parameters\nauth_cancel:cancelled\n",
    );
}

#[test]
fn companion_object_and_class_do_not_duplicate_ctor_args() {
    let result_src = r#"
package pkg

sealed abstract class Res[A] extends Product with Serializable {
  def detail: A
}
final case class Ok[A](detail: A) extends Res[A]
final case class Bad[A](detail: A) extends Res[A]
object Res {
  def fromBool[A](b: Boolean, d: A): Res[A] = if b then Ok(d) else Bad(d)
}
"#;
    let compat_src = r#"
package pkg

trait BaseConv[T] {
  def apply(x: T): T
}
sealed trait ConvLowPrio {
  def tag: String = "low"
}
trait Conv[T] extends BaseConv[T]
object Conv extends ConvLowPrio {
  def id(x: Int): Int = x
}
"#;
    let main = r#"
import pkg.*

object Main {
  def main(args: Array[String]): Unit = {
    println(Res.fromBool(true, 7) match { case Ok(d) => d; case Bad(d) => d })
    println(Res.fromBool(false, 9) match { case Ok(d) => d; case Bad(d) => d })
    println(Conv.tag)
    println(Conv.id(42))
  }
}
"#;
    let mods = compile_files(&[
        ("Main.scala", main),
        ("Res.scala", result_src),
        ("Conv.scala", compat_src),
    ]);
    assert_e2e_without_and_with_optimization(&mods, "7\n9\nlow\n42\n");
}

#[test]
fn seq_mkstring_length_head_and_string_compare_to() {
    let collections = r#"
package pkg

object Collections {
  def unfoldLeft[A, B](seed: B)(f: B => Option[(B, A)]): Seq[A] = {
    def loop(s: B)(ls: List[A]): List[A] = f(s) match {
      case Some((b, a)) => loop(b)(a :: ls)
      case None => ls
    }
    loop(seed)(Nil)
  }
}
"#;
    let version = r#"
package pkg

abstract class Ver(val name: String, val major: Int, val minor: Int) {
  def compare(that: Ver): Int = {
    val v = name.compareTo(that.name)
    if v != 0 then v
    else {
      val vv = major - that.major
      if vv != 0 then vv else minor - that.minor
    }
  }
}
object V10 extends Ver("HTTP", 1, 0)
object V11 extends Ver("HTTP", 1, 1)
"#;
    let main = r#"
import pkg.*

object Main {
  def main(args: Array[String]): Unit = {
    val xs = Collections.unfoldLeft(0) { n =>
      if n >= 5 then None else Some((n + 1, n * 10))
    }
    println(xs.mkString(","))
    println(xs.length)
    println(xs.head)
    val empty = Collections.unfoldLeft(5) { n =>
      if n >= 5 then None else Some((n + 1, n))
    }
    println(empty.length)
    println(V10.compare(V11) < 0)
    println(V11.compare(V10) > 0)
    println(V10.compare(V10) == 0)
    println("abc".compareTo("abd") < 0)
    println("abc".compareTo("abc") == 0)
    println("abd".compareTo("abc") > 0)
  }
}
"#;
    let mods = compile_files(&[
        ("Main.scala", main),
        ("Collections.scala", collections),
        ("Ver.scala", version),
    ]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "40,30,20,10,0\n5\n40\n0\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\n",
    );
}

#[test]
fn cross_file_case_object_patterns_companion_apply_and_extensions() {
    let parser = r#"
package pkg

object Parser {
  sealed abstract class InfoMode
  case object IgnoreInfo extends InfoMode
  case object UseInfo extends InfoMode
  case class GenInfo(filename: String) extends InfoMode
}
"#;
    let enum_setting = r#"
package pkg.enumset

sealed trait Setting
case class Named(name: String) extends Setting
case object UppercaseValues extends Setting
"#;
    let derived = r#"
package pkg.util

opaque type Derived[+I] = I

object Derived:
  def apply[I](i: I): Derived[I] = i

extension [I](d: Derived[I])
  def instance: I = d
"#;
    let wrapped = r#"
package pkg.api

infix opaque type Wrapped[T, P] = T

object Wrapped {
  def unsafeApply[T, P](t: T): Wrapped[T, P] = t
  extension [T, P](w: Wrapped[T, P]) {
    def value: T = w
  }
}
"#;
    let has_id = r#"
package pkg.id

trait HasId[T, Id] {
  def id(value: T): Id
}

object HasId {
  private class SimpleHasId[T, Id](fn: T => Id) extends HasId[T, Id] {
    def id(value: T): Id = fn(value)
  }
  def apply[T, Id](fn: T => Id): HasId[T, Id] = new SimpleHasId[T, Id](fn)
}
"#;
    let main = r#"
import pkg.Parser.*
import pkg.enumset.*
import pkg.util.*
import pkg.api.Wrapped
import pkg.id.*

object Main {
  def describe(m: InfoMode): String = m match {
    case IgnoreInfo => "ignore"
    case UseInfo => "use"
    case GenInfo(f) => "gen:" + f
  }
  def show(s: Setting): String = s match {
    case Named(n) => "name:" + n
    case UppercaseValues => "upper"
  }
  def main(args: Array[String]): Unit = {
    println(describe(IgnoreInfo))
    println(describe(UseInfo))
    println(describe(GenInfo("a.fir")))
    println(show(Named("Color")))
    println(show(UppercaseValues))
    val d: Derived[Int] = Derived(99)
    println(d.instance)
    val ds: Derived[String] = Derived("hello")
    println(ds.instance)
    val w: Wrapped[String, Int] = Wrapped.unsafeApply("ok")
    println(w.value)
    val h = HasId((x: Int) => x + 1)
    println(h.id(41))
  }
}
"#;
    let mods = compile_files(&[
        ("Main.scala", main),
        ("Parser.scala", parser),
        ("Setting.scala", enum_setting),
        ("Derived.scala", derived),
        ("Wrapped.scala", wrapped),
        ("HasId.scala", has_id),
    ]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "ignore\nuse\ngen:a.fir\nname:Color\nupper\n99\nhello\nok\n42\n",
    );
}
