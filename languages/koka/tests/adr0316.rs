//! ADR 0316: `local-var` parameters are cells, and a call of a structure copies it.
//!
//! The expected output is that of Koka 3.2.9.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, outputs_in_limited_heap,
};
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
    let error = "5:13: type mismatch: expected `pt`, found `int`";
    assert_error(&program("s(7, 8)"), error);
    assert_error(&program("s(z = 1)"), "no overload of `@copy`");
}

#[test]
fn adr0316_i8_vector_assignment_keeps_other_values() {
    assert_prints(
        r#"fun change(v : vector<int>) : <console,exn> ()
  var w := v
  w[0] := 9
  println(w[0].show ++ " " ++ v[0].show)

fun main()
  var v := vector-init-total(3, fn(i) i + 1)
  val w = v
  v[1] := 5
  println(w[1].show ++ " " ++ v[1].show)
  change(w)
  println(w[0])
  var z := [1,2,3].vector
  z.foreach fn(x)
    z[2] := 9
    println(x)
  println(z[2])
  var one := [7].vector
  one[0] := 8
  println(one[0])
"#,
        "2 5\n9 1\n1\n1\n2\n3\n9\n8\n",
    );
}

/// The vector takes 800 kB: it fits in the heap of the test, and with its copy it does not.
#[test]
fn adr0316_i9_unshared_vectors_are_not_copied() {
    let outputs = |before: &str, after: &str| {
        let source = format!(
            r#"fun main()
  println("start")
  var v := vector(100000, 1)
  {before}
  v[0] := 2
  v[99999] := 3
  println(v[0] + v[1] + v[99999])
  {after}
"#
        );
        outputs_in_limited_heap(&compile(&source).expect("compile"), 3 << 19)
    };
    for out in outputs("()", "()") {
        assert!(out.status.success(), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "start\n6\n");
    }
    for out in outputs("val w = v", "println(w[0])") {
        assert!(!out.status.success(), "the limit does not find a copy");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "start\n");
    }
}

/// `w` keeps the first vector, so the first assignment copies it. A second copy would need three
/// vectors at once, and they are 2,400,000 bytes, so the heap has no space for them. The vector is
/// long because Wasm has whole pages of memory, which hide the copies of 1,000 elements.
#[test]
fn adr0316_i9_assigning_every_element_copies_at_most_once() {
    let outputs = |inside: &str| {
        let source = format!(
            r#"fun main()
  println("start")
  var v := vector(100000, 1)
  val w = v
  for(0, 99999) fn(i)
    v[i] := i
    {inside}
  println(v[0] + v[500] + v[99999])
  println(w[500])
"#
        );
        outputs_in_limited_heap(&compile(&source).expect("compile"), 2_360_000)
    };
    for out in outputs("()") {
        assert!(out.status.success(), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "start\n100499\n1\n");
    }
    for out in outputs("if i == 500 then { val u = v; v[0] := 1; println(u[0]) }") {
        assert!(
            !out.status.success(),
            "the limit does not find a second copy"
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout), "start\n");
    }
}

#[test]
fn adr0316_i9_every_element_of_a_vector_is_assigned() {
    assert_prints(
        r#"fun main()
  var v := vector(1000, 0)
  val w = v
  for(0, 999) fn(i)
    v[i] := i
  println(v.list.sum)
  println(w.list.sum)
"#,
        "499500\n0\n",
    );
}
