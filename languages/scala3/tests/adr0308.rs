//! ADR 0308: a value that no `case` matches raises `scala.MatchError`.
//!
//! The expected lines are the output of Scala 3.5.0.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_ends_with, assert_e2e_without_and_with_optimization, outputs_wasm_and_native,
};
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)]).expect("compile")
}

#[test]
fn adr0308_i1_i3_i5_a_match_error_has_the_value_and_its_class() {
    assert_e2e_ends_with(
        &compile(include_str!("adr0308/errors.scala")),
        include_str!("adr0308/errors.out"),
        "Exception in thread \"main\" scala.MatchError: 3 (of class java.lang.Integer)\n",
        1,
    );
}

/// The value of the pattern is computed before `main`. Scala writes the exception as the cause of
/// an `ExceptionInInitializerError`.
#[test]
fn adr0308_i1_i6_a_pattern_of_an_object_stops_the_program() {
    for (pattern, text) in [
        (
            "val Some(_) = (None: Option[Int]): @unchecked",
            "None (of class scala.None$)",
        ),
        (
            "val (1, z) = (2, 3): @unchecked",
            "(2,3) (of class scala.Tuple2$mcII$sp)",
        ),
    ] {
        let mods = compile(&format!(
            "object Main {{\n  {pattern}\n  def main(a: Array[String]): Unit = println(\"m\")\n}}\n"
        ));
        let stderr = format!("Exception in thread \"main\" scala.MatchError: {text}\n");
        assert_e2e_ends_with(&mods, "", &stderr, 1);
    }
}

/// The class of a pair of numbers depends on where the program makes it, and a value of the type
/// `T` can have any class. Only `getMessage` needs them.
#[test]
fn adr0308_i5_a_message_that_is_not_known_stops_where_it_is_read() {
    let source = |read: &str| {
        format!(
            r#"object Main {{
  def gen[T](t: T): Int = t match {{ case 1 => 1 }}
  def pair(p: (Int, Int)): Int = p match {{ case (1, b) => b }}
  def main(a: Array[String]): Unit = {{
    println(try gen(2) catch {{ case _: MatchError => 7 }})
    println(try pair((2, 3)) catch {{ case _: MatchError => 8 }})
    {read}
  }}
}}
"#
        )
    };
    assert_e2e_without_and_with_optimization(&compile(&source("")), "7\n8\n");
    for (read, at) in [("gen(2)", "2:37"), ("pair((2, 3))", "3:44")] {
        let read = format!("try {read} catch {{ case e: MatchError => println(e.getMessage) }}");
        for out in outputs_wasm_and_native(&compile(&source(&read))) {
            assert!(!out.status.success(), "{out:?}");
            let text = [out.stdout, out.stderr].concat();
            let text = String::from_utf8_lossy(&text);
            let expected = format!("Main.scala:{at}: cannot determine the type for `getMessage`");
            assert!(text.contains(&expected), "{text}");
        }
    }
}
