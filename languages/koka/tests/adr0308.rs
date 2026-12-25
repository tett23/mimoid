//! ADR 0308: a match without a matching arm raises the exception of Koka, and an exception
//! that nothing catches is written as Koka writes it.
//!
//! The expected outputs are those of Koka 3.2.9, whose exit code is 0.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, outputs_wasm_and_native,
};
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn adr0308_i6_an_uncaught_exception_is_written() {
    let source = r#"fun f(n : int) : exn int
  if n > 1 then throw("in f") else n
fun main()
  println("hi")
  println(f(1))
  println(f(2))
"#;
    let mods = compile(source).expect("compile");
    for out in outputs_wasm_and_native(&mods) {
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "hi\n1\nuncaught exception: in f\n"
        );
        assert_eq!(out.status.code(), Some(1), "{out:?}");
    }
}

#[test]
fn adr0308_i1_a_match_names_its_place_and_definition() {
    assert_prints(
        r#"type color
  Red
  Green
  Blue

struct pt
  x : int
  y : int

type sh
  Ci(r : int)
  Sq(w : int, h : int)

fun t(name : string, act : () -> <exn,console> int) : console ()
  println(name ++ " " ++ try(fn(e) e.message, { act().show }))

fun top(c : color) : exn int
  match c
    Red -> 1
    Green -> 2

fun guards(n : int) : exn int
  match n
    k | k > 5 -> 1
      | k > 3 -> 2

fun two(a : int, b : int) : exn int
  match (a, b)
    (1, 1) -> 1
    (2, 2) -> 2

fun strs(s : string) : exn int
  match s
    "a" -> 1

fun lists(xs : list<int>) : exn int
  match xs
    Cons(x, Nil) -> x

fun inval(c : color) : exn int
  val v = match c
    Red -> 1
  v + 1

fun invar(c : color) : exn int
  var v := match c
    Red -> 1
  v := v + 1
  v

fun stmt(c : color) : <exn,console> int
  match c
    Red -> println("r")
  println("after")
  7

fun ign(c : color) : <exn,console> int
  val _ = match c
    Red -> 1
  println("after")
  7

fun local(c : color) : exn int
  fun go(d : color) : exn int
    match d
      Red -> 1
  go(c) + 1

fun lam(c : color) : exn int
  val f = fn(d : color) { match d { Red -> 1 } }
  f(c) + 1

fun lam2(c : color) : exn int
  [c].map(fn(d) { match d { Red -> 1 } }).sum

fun inarg(c : color) : exn int
  1 + (match c { Red -> 1 })

fun parm(c : color) : exn int
  match(c)
    Red -> 1

fun big(n : int) : exn int
  match n
    100000000000000000000000 -> 1

fun pval(c : sh) : exn int
  val Ci(r) = c
  r

fun plam(c : sh) : exn int
  val f = fn(Ci(r)) r
  f(c)

fun nest(c : color, d : color) : exn int
  match c
    Blue -> match d
      Red -> 1
    Red -> 2

fun main()
  t("top", { top(Blue) })
  t("guards", { guards(2) })
  t("two", { two(1, 2) })
  t("strs", { strs("b") })
  t("lists", { lists([1, 2]) })
  t("inval", { inval(Blue) })
  t("invar", { invar(Blue) })
  t("stmt", { stmt(Blue) })
  t("ign", { ign(Blue) })
  t("local", { local(Blue) })
  t("lam", { lam(Blue) })
  t("lam2", { lam2(Blue) })
  t("inarg", { inarg(Blue) })
  t("parm", { parm(Blue) })
  t("big", { big(3) })
  t("pval", { pval(Sq(1, 2)) })
  t("plam", { plam(Sq(1, 2)) })
  t("nest", { nest(Blue, Blue) })
  t("nest2", { nest(Green, Blue) })
  t("ok", { top(Red) })
"#,
        r#"top main(18, 3): top: pattern match failure
guards main(23, 3): guards: pattern match failure
two main(28, 3): two: pattern match failure
strs main(33, 3): strs: pattern match failure
lists main(37, 3): lists: pattern match failure
inval main(41,11): v: pattern match failure
invar main(46,12): invar: pattern match failure
stmt main(52, 3): _: pattern match failure
ign main(58,11): ign: pattern match failure
local main(65, 5): go: pattern match failure
lam main(70,27): f: pattern match failure
lam2 main(74,19): lam2: pattern match failure
inarg main(77, 8): inarg: pattern match failure
parm main(80, 3): parm: pattern match failure
big main(84, 3): big: pattern match failure
pval main(88, 3): pval: pattern match failure
plam main(92,14): f: pattern match failure
nest main(97,13): nest: pattern match failure
nest2 main(96, 3): nest: pattern match failure
ok 1
"#,
    );
}

#[test]
fn adr0308_i1_the_definition_is_the_nearest_name() {
    assert_prints(
        r#"type color
  Red
  Green
  Blue

struct pt
  x : int
  y : int

type sh
  Ci(r : int)
  Sq(w : int, h : int)

fun t(name : string, act : () -> <exn,console> int) : console ()
  println(name ++ " " ++ try(fn(e) e.message, { act().show }))

fun ifst(c : color) : <exn,console> int
  if c.is-blue then
    match c
      Red -> println("r")
  println("after")
  7

fun asg(c : color) : <exn,console> int
  var v := 1
  v := (match c { Red -> 1 })
  println("after")
  v

fun ret(c : color) : <exn,console> int
  if True then return (match c { Red -> 1 })
  8

fun blk(c : color) : exn int
  val x =
    val y = 1
    match c
      Red -> y
  x

fun blk2(c : color) : exn int
  val x =
    val y = 1
    match c { Red -> () }
    3
  x

fun forst(c : color) : <exn,console> int
  for(3) fn(i)
    match c
      Red -> println("r")
  7

fun forlast(c : color) : <exn,console> ()
  for(3) fn(i)
    match c
      Red -> println("r")

fun wth(c : color) : <exn,console> int
  with i <- foreach-ret([1])
  match c
    Red -> i

fun foreach-ret(xs : list<int>, f : int -> <exn,console> int) : <exn,console> int
  f(1)

effect fun ask(i : int) : int

fun hnd(c : color) : <exn,console> int
  with fun ask(i) match c { Red -> 1 }
  ask(1) + 1

effect ctl cask(i : int) : int

fun hnd2(c : color) : <exn,console> int
  with handler
    ctl cask(i) match c { Red -> resume(1) }
  cask(1) + 1

fun hnd3(c : color) : <exn,console> int
  with handler
    return(x : int) match c { Red -> x }
  2

fun hnd4(c : color) : <exn,console> int
  with finally
    match c { Red -> println("x") }
  2

effect val vv : int
fun hnd5(c : color) : <exn,console> int
  with val vv = (match c { Red -> 1 })
  vv + 1

fun dflt(c : color, x : int = 1 + (match c { Red -> 1 })) : <exn,console> int
  x

fun sh/wide(c : color) : <exn,console> int
  match c
    Red -> 1

fun (+-+)(c : color, d : color) : <exn,console> int
  match c
    Red -> 1

fun primed'(c : color) : <exn,console> int
  match c
    Red -> 1

fun dotm(c : color) : <exn,console> int
  1 + 2 + (match c { Red -> 1 })

fun appl(c : sh, f : sh -> <exn,console> int) : <exn,console> int
  f(c)

fun parv(c : color) : <exn,console> int
  val (x) = match c { Red -> 1 }
  x

fun annv(c : color) : <exn,console> int
  val x : int = 1 + (match c { Red -> 1 })
  x

fun tupv(c : color) : <exn,console> int
  val (x, y) = match c { Red -> (1, 2) }
  x

fun tabs(c : color) : <exn,console> int
  1 + /* あ */ (match c { Red -> 1 })

fun main()
  t("ifst", { ifst(Blue) })
  t("asg", { asg(Blue) })
  t("ret", { ret(Blue) })
  t("blk", { blk(Blue) })
  t("blk2", { blk2(Blue) })
  t("forst", { forst(Blue) })
  t("forlast", { forlast(Blue); 1 })
  t("wth", { wth(Blue) })
  t("hnd", { hnd(Blue) })
  t("hnd2", { hnd2(Blue) })
  t("hnd3", { hnd3(Blue) })
  t("hnd4", { hnd4(Blue) })
  t("hnd5", { hnd5(Blue) })
  t("primed'", { primed'(Blue) })
  t("dotm", { dotm(Blue) })
  t("parv", { parv(Blue) })
  t("annv", { annv(Blue) })
  t("tupv", { tupv(Blue) })
  t("tabs", { tabs(Blue) })
  t("dflt", { dflt(Blue) })
  t("wide", { sh/wide(Blue) })
  t("op", { Blue +-+ Blue })
"#,
        r#"ifst main(19, 5): _: pattern match failure
asg main(26, 9): _: pattern match failure
ret main(31,24): _: pattern match failure
blk main(37, 5): x: pattern match failure
blk2 main(44, 5): _: pattern match failure
forst main(50, 5): _: pattern match failure
forlast main(56, 5): forlast: pattern match failure
wth main(61, 3): wth: pattern match failure
hnd main(70,19): hnd: pattern match failure
hnd2 main(77,17): hnd2: pattern match failure
hnd3 main(82,21): hnd3: pattern match failure
hnd4 main(87, 5): hnd4: pattern match failure
hnd5 main(92,18): @value-vv-l92-c12: pattern match failure
primed' main(107, 3): primed': pattern match failure
dotm main(111,12): dotm: pattern match failure
parv main(117,13): x: pattern match failure
annv main(121,22): x: pattern match failure
tupv main(125,16): tupv: pattern match failure
tabs main(129,18): tabs: pattern match failure
dflt main(95,36): dflt: pattern match failure
wide main(99, 3): sh/wide: pattern match failure
op main(103, 3): (+-+): pattern match failure
"#,
    );
}

#[test]
fn adr0308_i1_a_pattern_of_a_val_is_a_match() {
    assert_prints(
        r#"type color
  Red
  Green
  Blue
type sh
  Ci(r : int)
  Sq(w : int, h : int)
fun t(name : string, act : () -> <exn,console> int) : console ()
  println(name ++ " " ++ try(fn(e) e.message, { act().show }))
fun vin(c : sh) : <exn,console> int
  1 + (val Ci(r) = c in r)
fun nm(c : color) : <exn,console> int
  match (match c { Red -> Green })
    Red -> 1
fun usv() : exn int
  val _x = match Blue { Red -> 1 }
  3
fun gen(c : color) : <exn,console> int
  val f = fn(x : int)
    match c { Red -> () }
    x
  f(1)
fun nested(c : color) : <exn,console> int
  fun a(i : int)
    val b = fn() { match c { Red -> i } }
    b()
  a(1)
fun dup(c : color) : <exn,console> int
  val x = { match c { Red -> 1 } }
  x
fun main()
  t("vin", { vin(Sq(1,2)) })
  t("nm", { nm(Blue) })
  t("nm2", { nm(Red) })
  t("usv", { usv() })
  t("gen", { gen(Blue) })
  t("nested", { nested(Blue) })
  t("dup", { dup(Blue) })
"#,
        r#"vin main(11, 8): vin: pattern match failure
nm main(13,10): nm: pattern match failure
nm2 main(13, 3): nm: pattern match failure
usv main(16,12): usv: pattern match failure
gen main(20, 5): _: pattern match failure
nested main(25,20): b: pattern match failure
dup main(29,13): x: pattern match failure
"#,
    );
}

#[test]
fn adr0308_i1_the_place_of_a_lazy_match_is_that_of_match() {
    assert_prints(
        r#"type color
  Red
  Green
  Blue
fun lz(c : color) : <exn,console> int
  lazy match c
    Red -> 1
fun main()
  try(fn(e) e.message.println, { lz(Blue).println })
"#,
        r#"main(6, 8): lz: pattern match failure
"#,
    );
}

#[test]
fn adr0308_i1_the_column_counts_bytes() {
    assert_prints(
        r#"type color
  Red
  Green
  Blue
fun a(c : color) : <exn,console> int
  ("あい".count) + (match c { Red -> 1 })
fun b(c : color) : <exn,console> int
  1 + /* é😀 */ (match c { Red -> 1 })
fun main()
  try(fn(e) e.message.println, { a(Blue).println })
  try(fn(e) e.message.println, { b(Blue).println })
"#,
        r#"main(6,23): a: pattern match failure
main(8,21): b: pattern match failure
"#,
    );
}

#[test]
fn adr0308_i4_integers_of_a_match_that_may_raise() {
    assert_prints(
        r#"type color
  Red
  Blue
fun t(act : () -> <exn,console> int) : console ()
  println(try(fn(e) e.message, { act().show }))
fun top(n : color) : exn int
  val f = fn(d : color) { match d { Red -> 9223372036854775807 } }
  f(n) + 1
fun top2(n : color) : exn int
  val f = fn(d : color) { match d { Red -> 4611686018427387904 } }
  f(n) + 4611686018427387904
fun top3(n : color) : exn int
  val f = fn(d : color) { match d { Red -> 4611686018427387903 } }
  f(n) * f(n) - f(n) + 1
fun main()
  t({ top(Blue) })
  t({ top(Red) })
  t({ top2(Red) })
  t({ top3(Red) })
"#,
        r#"main(7,27): f: pattern match failure
9223372036854775808
9223372036854775808
21267647932558653952625854909203349507
"#,
    );
}

/// The exit code of Koka 3.2.9 is 0.
#[test]
fn adr0308_i5_try_catches_the_exception_and_finally_runs() {
    let source = r#"type color
  Red
  Blue
fun g(c : color) : exn int
  match c
    Red -> 1
fun main()
  try(fn(e) println(e.message)) fn()
    with finally { println("fin") }
    g(Blue)
    println("after")
  match try(fn(_) 77, { g(Blue) })
    77 -> println("caught")
    _ -> println("other")
  val r = try(fn(e) match e.info { ExnPattern(l, d) -> l ++ "|" ++ d; _ -> "?" }) fn()
    g(Blue).show
  println(r)
  g(Red).println
  with finally { println("last") }
  g(Blue)
  println("after")
"#;
    let mods = compile(source).expect("compile");
    for out in outputs_wasm_and_native(&mods) {
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            r#"fin
main(5, 3): g: pattern match failure
caught
main(5, 3)|g
1
last
uncaught exception: main(5, 3): g: pattern match failure
"#
        );
        assert_eq!(out.status.code(), Some(1), "{out:?}");
    }
}
