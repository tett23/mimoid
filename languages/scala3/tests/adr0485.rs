//! ADR 0485: Scala 3 inner classes accessing enclosing class/trait members.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile_all(inputs: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let paths: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &paths)
}

fn assert_prints(inputs: &[(&str, &str)], expected: &str) {
    let mods = compile_all(inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0485_i1_inner_class_calls_enclosing_abstract_method() {
    let src = r#"abstract class Rep {
  def un(f: Int): Int = f + 1
  class Law {
    def ok(f: Int): Int = un(f)
  }
  def law: Law = new Law
}
class Rep2 extends Rep
@main def run(): Unit = println(new Rep2().law.ok(3))
"#;
    assert_prints(&[("Main.scala", src)], "4\n");
}

#[test]
fn adr0485_i1_i2_inherited_override_and_nested_var_mutation() {
    let src2 = r#"abstract class Rep {
  def un(f: Int): Int = f + 1
  class Law {
    def ok(f: Int): Int = un(f)
  }
  def law: Law = new Law
}
class Rep2 extends Rep {
  override def un(f: Int): Int = f + 10
}
class A {
  var x = 1
  lazy val z = 10
  trait Helper {
    def readZ: Int = z
  }
  class B {
    val y = 2
    class C extends Helper {
      val initX = x
      def inc(): Int = {
        x += y
        x
      }
    }
    class D(extra: Int = y) extends C {
      def this() = this(y + 1)
      def total: Int = inc() + extra + readZ + initX
    }
    class E(extra: Int = y) extends C {
      def value: Int = extra + readZ
    }
    def c = new C
    def d = new D
    def d0 = new D()
    def e = new E()
  }
  def b = new B
}
@main def run(): Unit = {
  println(new Rep2().law.ok(3))
  val a = new A
  println(a.b.c.inc())
  println(a.x)
  println(a.b.d.total)
  println(a.b.d0.initX)
  println(a.b.e.value)
}
"#;
    assert_prints(&[("Main.scala", src2)], "13\n3\n3\n21\n5\n12\n");
}

#[test]
fn adr0485_i3_shadowing_and_qualified_outer_this() {
    let src = r#"trait Run {
  def run(): Int
}
class O {
  def v: Int = 10
  var count: Int = 4
  class I {
    def v: Int = 1
    def sum: Int = v + O.this.v
    def mk: Run = new Run {
      def run(): Int = {
        O.this.count += 2
        O.this.v + O.this.count
      }
    }
  }
  def i = new I
}
@main def run(): Unit = {
  val o = new O
  println(o.i.sum)
  println(o.i.mk.run())
  println(o.count)
}
"#;
    assert_prints(&[("Main.scala", src)], "11\n16\n6\n");
}

#[test]
fn adr0485_i4_path_dependent_new_and_missing_outer_error() {
    let ok_src = r#"abstract class Rep {
  def un(f: Int): Int = f + 1
  class Law {
    def ok(f: Int): Int = un(f)
  }
}
class Rep2 extends Rep
@main def run(): Unit = {
  val r = new Rep2
  val l = new r.Law
  println(l.ok(3))
}
"#;
    assert_prints(&[("Main.scala", ok_src)], "4\n");

    let err_src = r#"class O {
  class I
}
@main def run(): Unit = {
  val x = new O.I
}
"#;
    let err = compile_all(&[("Main.scala", err_src)])
        .expect_err("new O.I without an enclosing instance must fail at compile time");
    assert!(
        err.contains("missing enclosing instance") || err.contains("O__I"),
        "unexpected error: {err}"
    );
}

#[test]
fn adr0485_i5_object_nested_class_unchanged() {
    let src = r#"object O {
  def f(x: Int): Int = x + 1
  class C {
    def g: Int = f(2)
  }
}
@main def run(): Unit = println(new O.C().g)
"#;
    assert_prints(&[("Main.scala", src)], "3\n");
}
