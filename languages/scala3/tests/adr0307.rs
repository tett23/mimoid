//! ADR 0307: an expression, operator or pattern that the frontend cannot lower is an error, and in
//! the embedded library it stops the program where it runs.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use mimoid_lang_common::names::NameEnv;
use mimoid_scala3::lower::{FRONTEND, collect_interface, compile_source, parse};
use std::path::Path;
use std::sync::Arc;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)])
}

fn prints(source: &str, expected: &str) {
    assert_e2e_without_and_with_optimization(&compile(source).expect(source), expected);
}

/// The `body` of a function that is never called is rejected with `message` at its `@@`.
fn rejects(body: &str, message: &str) {
    let marked = format!(
        "object Main:\n  def unused(x: Int): Int =\n    {body}\n    0\n  def main(args: Array[String]): Unit = println(1)\n"
    );
    let at = marked.find("@@").expect("a marked place");
    let line = marked[..at].matches('\n').count() + 1;
    let column = at - marked[..at].rfind('\n').expect("a line before");
    let error = compile(&marked.replace("@@", "")).expect_err(body);
    assert_eq!(
        error,
        format!("Main.scala:{line}:{column}: {message}"),
        "{body}"
    );
}

#[test]
fn adr0307_i1_an_expression_without_a_lowering_is_an_error() {
    for (body, rule) in [
        (
            "def g(a: Int): Int = a\n    println(g(@@a = 1))",
            "ExprInParens",
        ),
        (
            "def g(a: Int): Int = a\n    var a = 0\n    println(g(@@a = 1))",
            "ExprInParens",
        ),
        ("throw new @@RuntimeException(\"a\", null)", "NewBody"),
    ] {
        rejects(body, &format!("unsupported expression `{rule}`"));
    }
}

#[test]
fn adr0307_i1_an_operator_without_a_lowering_is_an_error() {
    for (body, op) in [
        ("println(1.5 @@% 2.0)", "%"),
        ("println(@@~1.5)", "~"),
        ("println(List(1) @@- 2)", "-"),
    ] {
        rejects(body, &format!("unsupported operator `{op}`"));
    }
}

#[test]
fn adr0307_i1_a_pattern_without_a_lowering_is_an_error() {
    for (pattern, rule) in [
        ("@@n: String", "Pattern1"),
        ("(@@n: String)", "Pattern1"),
        ("Some(@@n: Int)", "Pattern1"),
        ("List(@@ns*)", "PatternItem"),
        ("@@`x`", "SimplePattern"),
        ("@@s\"a\"", "Literal"),
    ] {
        let body = format!("x match {{ case {pattern} => 1; case _ => 2 }}");
        rejects(&body, &format!("unsupported pattern `{rule}`"));
    }
}

/// `main` with the module `Lib`, which is compiled as a source of the embedded library.
fn with_library(main: &str) -> Vec<FrontendCoreModule> {
    const LIBRARY: &str = r#"package lib
object Lib:
  def next(x: Int): Int = x + 1
  def loop(x: Int): Int =
    println(next(a = 1))
    x
  def typed(x: Int): Int = x match
    case 1 => 7
    case s: String => 8
    case _ => 9
"#;
    // The indices of the embedded sources start at 10,000. The types of both are in one inference.
    let inputs = [("Main.scala", main, 0), ("lib/Lib.scala", LIBRARY, 10_001)];
    let parsed = inputs.map(|(path, source, index)| {
        let cst = parse(source).expect(path);
        (Path::new(path), cst, index)
    });
    let interfaces: Vec<_> = parsed
        .iter()
        .map(|(path, cst, index)| collect_interface(path, cst, *index).expect("interface"))
        .collect();
    let mut env = NameEnv::from_interfaces(&interfaces);
    let csts = parsed.each_ref().map(|(_, cst, _)| cst.clone());
    let infer = FRONTEND.infer.expect("the inference");
    env.inference = Arc::new(infer(&[], &csts, &env));
    let modules = parsed
        .iter()
        .map(|(path, cst, index)| compile_source(path, cst, *index, *index == 0, &env))
        .collect::<Result<Vec<_>, _>>()
        .expect("compile");
    let finish = FRONTEND.compile_library.expect("the embedded library");
    finish(&[], &[], &env, modules).expect("link")
}

#[test]
fn adr0307_i2_unused_library_code_does_not_change_the_output() {
    let program = with_library(
        r#"import lib.Lib
object Main:
  def main(args: Array[String]): Unit =
    println(Lib.next(1))
    println(Lib.typed(1))
"#,
    );
    assert_e2e_without_and_with_optimization(&program, "2\n7\n");
}

#[test]
fn adr0307_i3_the_library_stops_where_it_runs() {
    for (call, message) in [
        ("loop(1)", "5:18: unsupported expression `ExprInParens`"),
        ("typed(2)", "9:10: unsupported pattern `Pattern1`"),
    ] {
        let program = with_library(&format!(
            r#"import lib.Lib
object Main:
  def main(args: Array[String]): Unit =
    println("before")
    val r = try Lib.{call} catch case e: Throwable => 0
    println(r)
"#
        ));
        assert_e2e_stops_after(&program, &format!("before\nlib/Lib.scala:{message}\n"));
    }
}

#[test]
fn adr0307_i4_a_float_pattern_matches_an_equal_float() {
    prints(
        r#"object Main:
  def f(x: Double): Int = x match
    case 1.5 => 1
    case -2.5 => 2
    case _ => 3
  def main(args: Array[String]): Unit =
    println(f(9.5))
    println(f(1.5))
    println(f(-2.5))
"#,
        "3\n1\n2\n",
    );
}

#[test]
fn adr0307_i4_finally_runs_once() {
    prints(
        r#"object Main:
  def run(fail: Boolean): Int =
    try
      try
        println("body")
        if fail then throw new RuntimeException("boom")
        1
      finally println("cleanup")
    catch case e: Throwable => 2
  def replaced(): String =
    try
      try "value"
      finally throw new RuntimeException("later")
    catch case e: Throwable => "replaced"
  def caught(): Int =
    try throw new RuntimeException("boom")
    catch case _: Throwable => 3
    finally println("after catch")
  def main(args: Array[String]): Unit =
    println(run(false))
    println(run(true))
    println(replaced())
    println(caught())
"#,
        "body\ncleanup\n1\nbody\ncleanup\n2\nreplaced\nafter catch\n3\n",
    );
}

/// `new` of an exception of the library made its message instead of the exception.
#[test]
fn adr0307_i4_an_exception_of_the_library_is_an_instance() {
    prints(
        r#"object Main:
  def message(n: Int): String =
    try
      if n > 0 then throw new RuntimeException("boom")
      throw new IllegalArgumentException("bad")
    catch case e: Throwable => e.getMessage
  def main(args: Array[String]): Unit =
    println(message(1))
    println(message(0))
    println(new Exception("made").getMessage)
"#,
        "boom\nbad\nmade\n",
    );
}

/// Each type has its own length.
#[test]
fn adr0307_i4_length_follows_the_type() {
    prints(
        r#"object Main:
  def size(xs: List[Int]): Int = xs.length
  def width(s: String): Int = s.length
  def main(args: Array[String]): Unit =
    println(List(1, 2, 3).length)
    println(size(List(4, 5)))
    println(width("abcd"))
    println(new Array[Int](6).length)
"#,
        "3\n2\n4\n6\n",
    );
}

#[test]
fn adr0307_i5_unit_and_wildcards_are_kept() {
    prints(
        r#"object Main:
  def nothing(): Unit = {}
  def last(x: Int): Int = if x > 0 then return 1 else return 2
  def main(args: Array[String]): Unit =
    nothing()
    val u = ()
    u match { case _ => println("any") }
    u match { case () => println("unit") }
    1 match { case 2 => println("two"); case _ => }
    println(last(1))
    println(last(0))
"#,
        "any\nunit\n1\n2\n",
    );
}

/// A statement in the body of a `case class` or an `enum` would run for each value.
#[test]
fn adr0307_i1_a_statement_in_a_body_without_a_lowering_is_an_error() {
    for source in [
        "case class A(x: Int) {\n  println(x)\n}\n",
        "case class A(x: Int) {\n  println(x)\n  def f: Int = x\n}\n",
        "enum A {\n  println(1)\n  case B\n}\n",
    ] {
        let source =
            format!("{source}object Main {{ def main(a: Array[String]): Unit = println(1) }}\n");
        let error = compile(&source).expect_err(&source);
        assert_eq!(error, "Main.scala:2:3: unsupported expression `Expr`");
    }
}

/// The lowering does not add the default of an argument that a call leaves out.
#[test]
fn adr0307_i1_a_call_without_an_argument_that_has_a_default_is_an_error() {
    for (before, call) in [
        ("def d(x: Int = 5): Int = x", "d()"),
        ("def d(a: Int)(x: Int = 5): Int = x + a", "d(1)()"),
        ("def d(a: Int, x: Int = 5): Int = x + a", "d(1)"),
        ("extension (a: Int) def d(x: Int = 5): Int = x", "3.d()"),
        ("object O { def d(x: Int = 5): Int = x }", "O.d()"),
        ("class M { def d(x: Int = 5): Int = x }", "(new M).d()"),
        ("class M(val x: Int = 5)", "(new M()).x"),
        ("case class C(a: Int, x: Int = 5)", "C(1).x"),
        ("enum E { case A(x: Int = 5) }", "E.A()"),
        ("trait T(val x: Int = 5)\nclass M extends T", "(new M).x"),
        (
            "trait T { def d(x: Int = 5): Int }\nclass M extends T { def d(x: Int): Int = x }",
            "(new M).d()",
        ),
    ] {
        let source = format!(
            "{before}\nobject Main {{ def main(a: Array[String]): Unit = println({call}) }}\n"
        );
        let error = compile(&source).expect_err(&source);
        assert!(error.starts_with("Main.scala:"), "{source}{error}");
        assert!(
            error.contains(": unsupported expression `"),
            "{source}{error}"
        );
    }
    prints(
        r#"def d(a: Int, x: Int = 5): Int = x + a
class M(val x: Int = 5) { def d(x: Int = 5): Int = x }
case class C(a: Int, x: Int = 5)
object Main:
  def main(args: Array[String]): Unit =
    println(d(1, 2))
    println((new M(3)).x + (new M(3)).d(4))
    println(C(1, 6))
"#,
        "3\n7\nC(1,6)\n",
    );
}
