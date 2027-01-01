//! Regression tests for Koka gaps exposed by Docker Koka 3.2.9/3.2.2 comparisons:
//! - files without a `module` header default declarations to `pub` (`koka-community/html`)
//! - bare function effect operations eta-expand when passed as values (`koka-community/html`)
//! - overload resolution eliminates candidates with unresolvable implicits (`koka-hlib`)
//! - dot-call syntax `f.(args)` invokes the receiver expression (`koka-ui`)

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

fn compile_many(files: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let owned: Vec<_> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &owned)
}

fn assert_prints(files: &[(&str, &str)], expected: &str) {
    let mods = compile_many(files).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn moduleless_file_defaults_declarations_to_public() {
    assert_prints(
        &[
            (
                "main.kk",
                r#"import api

fun main()
  println(make-widget("ok").show)
"#,
            ),
            (
                "api.kk",
                r#"pub import widget
"#,
            ),
            (
                "widget.kk",
                r#"type widget
  Widget(label : string)

fun make-widget(label : string) : widget
  Widget(label)

fun widget/show(w : widget) : string
  "widget:" ++ w.label

private fun secret() : int
  1
"#,
            ),
        ],
        "widget:ok\n",
    );
}

#[test]
fn bare_effect_op_value_eta_expands() {
    assert_prints(
        &[(
            "main.kk",
            r#"effect collect
  fun emit(s : string) : ()

fun emit-all(items : list<string>) : <collect> ()
  items.foreach(emit)

fun main()
  var acc := []
  with handler
    fun emit(s)
      acc := Cons(s, acc)
    return(_)
      println(acc.reverse.join(","))
  emit-all(["a", "b", "c"])
"#,
        )],
        "a,b,c\n",
    );
}

#[test]
fn overload_resolution_eliminates_unresolvable_implicit() {
    assert_prints(
        &[(
            "main.kk",
            r#"fun thunk/pick(f : () -> int) : int
  f()

fun container/pick(c : m<a>, ?extract : m<a> -> int) : int
  c.extract

fun list/extract(xs : list<int>) : int
  match xs
    Cons(x, _) -> x
    Nil -> 0

fun main()
  val a = pick
    42
  val b = [7, 8].pick
  println(a.show ++ "," ++ b.show)
"#,
        )],
        "42,7\n",
    );
}

#[test]
fn dot_call_syntax_applies_receiver_expression() {
    assert_prints(
        &[(
            "main.kk",
            r#"struct box
  draw : (int, int) -> console ()

fun main()
  val b = Box(fn(x, y) println((x + y).show))
  b.box/draw.(20, 22)
"#,
        )],
        "42\n",
    );
}
