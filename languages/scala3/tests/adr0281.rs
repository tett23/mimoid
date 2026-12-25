//! Root ADR 0281: names that were the same symbol before are different functions.

use mimoid::frontend_ir::{FrontendExpr, PrimOp};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_scala3::lower::FRONTEND;
use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn adr0281_i6_names_with_equal_old_symbols() {
    let src = r#"def `+?`(n: Int): Int = n + 1
def _plus_q(n: Int): Int = n + 2
def `a-b`(n: Int): Int = n + 3
def a_b(n: Int): Int = n + 4

@main def run(): Unit =
  println(`+?`(1))
  println(_plus_q(1))
  println(`a-b`(1))
  println(a_b(1))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("p.scala"), src)]).expect("compile");
    let funcs: Vec<_> = mods.iter().flat_map(|m| &m.funcs).collect();
    let names: BTreeSet<&str> = funcs.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names.len(), funcs.len());
    for (name, added) in [("_0_pl_hk", 1), ("_plus_q", 2), ("_0a_mnb", 3), ("a_b", 4)] {
        let f = funcs.iter().find(|f| f.name == name).expect(name);
        // `Int` has 32 bits (ADR 0312, section 2): the sum is in the shift that wraps it.
        let mut sum = &f.body;
        while let FrontendExpr::Prim { op, args, .. } = sum
            && *op != PrimOp::Add
        {
            sum = &args[0];
        }
        let FrontendExpr::Prim { args, .. } = sum else {
            panic!("{name}: {:?}", f.body);
        };
        assert_eq!(args[1], FrontendExpr::IntLit(added), "{name}");
    }
}

#[test]
fn adr0281_i6_a_class_keeps_its_name_as_a_type() {
    let src = r#"class A_(n: Int):
  var kept: Int = 1
  def twice: Int = n * 2
  def keep(): Int =
    A_.this.kept = 6
    kept

case class `B-C`(n: Int)

def f(a: A_): Int = a.twice
def g(b: `B-C`): Int = b.n

@main def run(): Unit =
  val a = A_(4)
  println(f(a))
  println(g(`B-C`(5)))
  println(a.keep())
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("p.scala"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "8\n5\n6\n");
}

/// The core names its own functions `f__1cps`, so a user function `cps` must stay an ordinary one.
#[test]
fn adr0281_i6_a_function_named_cps() {
    let src = r#"def len(xs: List[Int]): Int = xs match
  case Nil => 0
  case _ :: r => 1 + len(r)

def cps(k: List[Int] => Int, xs: List[Int]): Int = xs match
  case Nil => k(Nil)
  case x :: r => cps((a: List[Int]) => k(x :: a), r)

def hand(k: List[Int] => Int, xs: List[Int]): Int = k(xs.map((x: Int) => x + 1))

def loop(n: Int, f: (List[Int] => Int, List[Int]) => Int, g: (List[Int] => Int, List[Int]) => Int, acc: Int): Int =
  if n == 0 then acc
  else loop(n - 1, g, f, acc + f((a: List[Int]) => len(a), List(n, 2, 3)))

@main def run(): Unit = println(loop(1000, cps, hand, 0))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("main.scala"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "3000\n");
}
