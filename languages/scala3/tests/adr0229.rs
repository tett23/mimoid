//! ADR 0229: a guarded or-pattern inside a function that calls itself in a non-tail position.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

#[test]
fn adr0229_a2_guarded_or_pattern_in_recursion() {
    let src = r#"enum T:
  case B(l: T)
  case C(l: T)
  case N

def g(k: Int, t: T): T = t match
  case T.B(T.N) | T.C(T.N) if k > 9 => T.N
  case T.B(l) => T.B(g(k, l))
  case T.C(l) => T.C(g(k, l))
  case T.N => T.B(T.N)

def size(t: T): Int = t match
  case T.B(l) => 1 + size(l)
  case T.C(l) => 1 + size(l)
  case T.N => 0

object Main:
  def main(args: Array[String]): Unit =
    println(size(g(1, T.B(T.C(T.N)))))
    println(size(g(10, T.B(T.C(T.N)))))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.scala"), src)])
        .expect("the source should compile");
    assert_e2e_wasm_and_native(&mods, "3\n1\n");
}
