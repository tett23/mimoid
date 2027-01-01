//! ADR 0074: Koka type alias (`alias`) declaration export and expansion.
//! One test per row of the boundary table; runnable rows verify both native and Wasm.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(inputs: &[(&str, &str)], expected: &str) {
    let paths: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    let mods = compile_program(&FRONTEND, &paths).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0074_i1_local_alias_unifies_with_underlying_type() {
    let main = r#"alias my-list = list<int>

fun len(xs : my-list) : int
  xs.length

fun main()
  println(len([1, 2, 3]))
"#;
    assert_prints(&[("main.kk", main)], "3\n");
}

#[test]
fn adr0074_i2_pub_alias_with_type_param_works_across_modules() {
    let a = "module a\n\npub alias box<a> = (int, a)\n";
    let main = "import a\n\nfun first(p : box<string>) : int\n  p.fst\n\nfun main()\n  println(first((7, \"ok\")))\n";
    assert_prints(&[("main.kk", main), ("a.kk", a)], "7\n");
}

#[test]
fn adr0074_i3_private_alias_is_not_visible_from_other_module() {
    let a = "module a\n\nalias hidden = int\n";
    let main = "import a\n\nfun f(x : hidden) : int\n  x + 1\n\nfun main()\n  println(f(1))\n";
    compile_program(
        &FRONTEND,
        &[(Path::new("main.kk"), main), (Path::new("a.kk"), a)],
    )
    .expect_err("private alias must not expand outside its module");
}

#[test]
fn adr0074_i4_nested_parameterized_aliases_expand_transitively() {
    let main = r#"alias inner<a> = list<a>
alias outer<a> = inner<(string, a)>

fun head-key(xs : outer<int>) : string
  match xs
    Cons((k, _), _) -> k
    Nil -> ""

fun main()
  println(head-key([("k", 1)]))
"#;
    assert_prints(&[("main.kk", main)], "k\n");
}

#[test]
fn adr0074_i5_cyclic_alias_reports_error() {
    let main = r#"alias loop-a = loop-b
alias loop-b = loop-a

fun f(x : loop-a) : int
  1

fun main()
  println(1)
"#;
    let err = compile_program(&FRONTEND, &[(Path::new("main.kk"), main)])
        .expect_err("expected cyclic type alias error");
    assert!(
        err.contains("cyclic type alias"),
        "expected `cyclic type alias`, got: {err}"
    );
}

#[test]
fn adr0074_i1_local_val_alias_annotation_expands() {
    let main = r#"struct item
  label : string

alias items = list<item>

fun main()
  val xs : items = [Item("ok")]
  xs.foreach fn(x)
    println(x.label)
"#;
    assert_prints(&[("main.kk", main)], "ok\n");
}

#[test]
fn adr0074_i4_exported_function_type_expands_transitive_aliases() {
    let model = "module alias-model\n\npub alias disposer<e> = () -> <exn|e> ()\n";
    let facade = r#"module alias-wrap

import alias-model

pub alias stopper<e> = alias-model/disposer<e>

pub fun make-stop() : stopper<<>>
  fn() ()
"#;
    let main = r#"module alias-consumer

import alias-wrap

pub fun main()
  val stop = make-stop()
  stop()
  println(42)
"#;
    assert_prints(
        &[
            ("pkg/alias-consumer.kk", main),
            ("pkg/alias-wrap.kk", facade),
            ("pkg/alias-model.kk", model),
        ],
        "42\n",
    );
}

#[test]
fn adr0074_i4_exported_alias_uses_the_defining_import_when_the_caller_shadows_it() {
    let model = "module alias-model\n\npub alias disposer<a> = () -> a\n";
    let facade = r#"module alias-wrap

import selected = alias-model

pub alias stopper<a> = selected/disposer<a>

pub fun make-stop() : stopper<int>
  fn() 42
"#;
    let shadow = "module alias-shadow\n\npub alias disposer<a> = a\n";
    let main = r#"module alias-consumer

import pkg/alias-wrap
import selected = alias-shadow

pub fun main()
  val stop = make-stop()
  println(stop())
"#;
    assert_prints(
        &[
            ("caller/alias-consumer.kk", main),
            ("pkg/alias-wrap.kk", facade),
            ("pkg/alias-model.kk", model),
            ("caller/alias-shadow.kk", shadow),
        ],
        "42\n",
    );
}
