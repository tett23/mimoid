//! Dotted application of Koka function values.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

#[test]
fn adr0398_i1_a1_applies_dotted_function_values() {
    let source = r#"type subscription
  Subscription(cancel: () -> int)
fun make()
  println("callee")
  fn(x: int) x + 1
fun argument()
  println("argument")
  11
fun main()
  val s = Subscription(fn() 42)
  println(s.cancel.())
  println(make().(argument()))
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "42\ncallee\nargument\n12\n");
}

#[test]
fn adr0398_i2_a1_reports_dotted_call_type_errors() {
    for call in ["f.()", "f.(\"wrong\")"] {
        let source = format!("fun main()\n  val f = fn(x: int) x + 1\n  println({call})\n");
        let error = compile_program(&FRONTEND, &[(Path::new("main.kk"), &source)])
            .expect_err("invalid dotted application");
        assert!(
            error.contains("main.kk:3:") && error.contains("type mismatch"),
            "{error}"
        );
    }
}
