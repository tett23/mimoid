//! Regression tests for Koka wildcard-parameter lambda lowering (`_`).
//! Exposes `HeikoRibberink/koka-hlib :: hlib/patterns/generator.kk:68:4`
//! (`generator { yield(1); yield(2); yield(3) }.foreach(_.show.println)`).

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

fn compile_many(files: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let owned: Vec<_> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &owned)
}

fn assert_prints(source: &str, expected: &str) {
    let mods = compile_many(&[("main.kk", source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn wildcard_dot_chain_in_foreach_argument() {
    assert_prints(
        r#"effect yield
  ctl yield(x : int) : ()

fun generator(action : () -> <yield,console> ()) : (() -> <yield,console> ())
  action

fun collect-gen(action : () -> <yield,console> ()) : console list<int>
  var acc := []
  with handler
    ctl yield(x)
      acc := Cons(x, acc)
      resume(())
    return(_)
      acc.reverse
  action()

fun gen/foreach(action : () -> <yield,console> (), f : int -> console ()) : console ()
  val items = collect-gen(action)
  items.foreach(f)

fun main()
  generator
    yield(1)
    yield(2)
    yield(3)
  .foreach(_.show.println)
  [4, 5].foreach(_.show.println)
"#,
        "1\n2\n3\n4\n5\n",
    );
}

#[test]
fn wildcard_binary_op_in_map_and_filter() {
    assert_prints(
        r#"fun main()
  val xs = [1, 2, 3, 4].map(_ + 1).filter(_ > 2)
  println(xs.map(_.show).join(","))
"#,
        "3,4,5\n",
    );
}

#[test]
fn wildcard_multi_arg_zipwith_and_partial_app() {
    assert_prints(
        r#"fun add-pair(x : int, y : int) : int
  x * 10 + y

fun main()
  val sums = zipwith([1, 2, 3], [10, 20, 30], _ + _)
  println(sums.map(_.show).join(","))

  val f = add-pair(_, 2)
  println(f(4).show)

  val g = add-pair(_, _)
  println(g(3, 7).show)

  val maxed = zipwith([1, 5, 2], [3, 2, 4], _.inc.max(_))
  println(maxed.map(_.show).join(","))
"#,
        "11,22,33\n42\n37\n3,6,4\n",
    );
}

#[test]
fn wildcard_bare_pattern_ignored_val_and_named_underscore_unchanged() {
    assert_prints(
        r#"fun ignore-named(_unused : int) : int
  99

fun first-or-zero(xs : list<int>) : int
  match xs
    Cons(x, _) -> x
    _ -> 0

fun main()
  val _ = 123
  val _ignored = 456
  println(ignore-named(7).show)
  println(first-or-zero([42, 99]).show)
  println(first-or-zero([]).show)
  match (10, 20)
    (_, b) -> println(b.show)
"#,
        "99\n42\n0\n20\n",
    );
}

#[test]
fn wildcard_inside_nested_call_and_named_arg() {
    assert_prints(
        r#"fun scale(factor : int, value : int) : int
  factor * value

fun main()
  val xs = [1, 2, 3].map(scale(factor = 10, value = _))
  println(xs.map(_.show).join(","))
  val ys = [1, 2, 3].map(inc(_))
  println(ys.map(_.show).join(","))
"#,
        "10,20,30\n2,3,4\n",
    );
}

#[test]
fn wildcard_prefix_op_and_parenthesized_call() {
    assert_prints(
        r#"fun main()
  val xs = [True, False, True].map(!_)
  println(xs.map(fn(b) if b then "T" else "F").join(","))
  val y = (_ + 1)(41)
  println(y.show)
"#,
        "F,T,F\n42\n",
    );
}
