//! ADR 0316: `local-var` parameters are cells, and a call of a structure copies it.
//!
//! The expected output is that of Koka 3.2.9.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

fn assert_error(source: &str, expected: &str) {
    let error = compile(source).expect_err("error");
    assert!(error.contains(expected), "{error}");
}

#[test]
fn adr0316_a1_programs_print_as_in_the_reference() {
    assert_prints(
        r#"import std/num/float64

struct pt { x : int; y : int }
struct inner(k : string, v : float64 = 1.5)

fun noisy(q : pt) : console pt
  println("once")
  q

val top = Pt(1, 2)

fun main()
  val r = ref(1)
  r.modify fn(x) { x := x + 4 }
  println(!r)
  val s = Pt(1, 2)
  val t = s(x = 3)
  println(t.x.show ++ " " ++ t.y.show ++ " " ++ s.x.show)
  println(noisy(s)(y = 7).y)
  println(s().y)
  var m := Pt(5, 6)
  m := m(y = m.x + 1)
  println(m.x.show ++ " " ++ m.y.show)
  val u = top(y = 9, x = 8)
  println(u.x.show ++ " " ++ u.y.show)
  val i = Inner("a")
  println(i(k = "b").v)
  println((1, "z")(fst = 4).fst)
  println([Pt(1,1), Pt(2,2)].map(fn(q) q(x = q.y + 10).x).show)
"#,
        "5\n3 2 1\nonce\n7\n2\n5 6\n8 9\n1.5\n4\n[11,12]\n",
    );
}

#[test]
fn adr0316_a1_a_copy_shares_the_references() {
    assert_prints(
        r#"import std/core/unsafe

struct cellp { name : string; c : ref<global,int> }

fun main()
  val a = Cellp("a", unsafe-total{ ref(1) })
  val b = a(name = "b")
  set(b.c, 5)
  println(a.name ++ b.name ++ (!a.c).show)
"#,
        "ab5\n",
    );
}

#[test]
fn adr0316_a1_a_structure_is_not_called() {
    let program = |call: &str| {
        format!(
            "struct pt {{ x : int; y : int }}\n\nfun main()\n  val s = Pt(1, 2)\n  println({call}.x)\n"
        )
    };
    let error = "a value of type `pt` is not a function";
    assert_error(&program("s(7, 8)"), error);
    assert_error(&program("s(z = 1)"), "no overload of `@copy`");
}
