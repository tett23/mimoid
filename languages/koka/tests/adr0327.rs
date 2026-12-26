//! ADR 0327: the remaining forms of Koka expressions and patterns.
//!
//! The expected outputs are those of Koka 3.2.9.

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

#[test]
fn adr0327_i1_with_passes_the_rest_of_the_block() {
    assert_prints(
        r#"fun f(k : () -> <console|e> int) : <console|e> int
  println("f"); k() + 1
fun g(a : int, k : () -> <console|e> int) : <console|e> int
  println("g" ++ a.show); k() * a
fun h(a : int, b : int, k : () -> <console|e> int) : <console|e> int
  println(show(a) ++ show(b)); k() + a * b
fun o(k : () -> int, n : int = 3) : int
  k() * n
fun paired(k : (int, int) -> int) : int
  k(1, 2)
struct pt
  x : int
  y : int
fun t1()
  with f
  10
fun t2()
  with g(3)
  println("in")
  20
fun t3()
  with h(1, b = 2)
  with g(2)
  val q = 5
  q + 1
fun t4()
  with o
  7
fun t5()
  with x <- [1, 2].foreach
  println(x)
fun t6()
  with x = [1, 2].foreach()
  println(x)
  println("-")
fun t7(xs : list<int>)
  with x : int <- xs.map
  x + 1
fun t8()
  with _ <- [1, 2].map
  "u"
fun t9(xs : list<int>)
  with x <- xs.map
  if x == 2 then return 0
  x * 10
fun t10()
  with (g(3))
  1
fun t11()
  with fn(k : () -> int) k() + 100
  1
fun t12()
  val fs = [fn(k : () -> int) k() + 5]
  val r = (with f in 3)
  r
fun t13()
  var acc := 0
  with i <- [4].foreach
  acc := acc + i
  println(acc)
fun t14()
  with x <- for(1, 3)
  with y <- for(x, 3)
  println(x.show ++ y.show)
fun t15() : <div,console,exn> int
  with try fn(e) { println(e.message); 1 }
  throw("bad")
fun t16()
  with finally { println("end") }
  println("body")
  3
fun main()
  println(t1())
  println(t2())
  println(t3())
  println(t4())
  t5(); t6()
  println(t7([])); println(t7([5])); println(t8()); println(t9([1,2,3])); println(t10()); println(t11()); println(t12())
  t13(); t14()
  println(t15()); println(t16())
"#,
        "f\n11\ng3\nin\n60\n12\ng2\n14\n21\n1\n2\n1\n-\n2\n-\n[]\n[6]\n[\"u\",\"u\"]\n[10,0,30]\ng3\n3\n101\nf\n4\n4\n11\n12\n13\n22\n23\n33\nbad\n1\nbody\nend\n3\n",
    );
}

#[test]
fn adr0327_i2_i3_constructor_contexts() {
    assert_prints(
        r#"fun nz(n : int) : console int
  println("e" ++ n.show); n
struct pt<a>
  x : int
  y : a
  z : int
type tree
  Bin(l : tree, v : int, r : tree)
  Tip
fun depth(t : tree) : div string
  match t
    Bin(l, v, r) -> "(" ++ depth(l) ++ v.show ++ depth(r) ++ ")"
    Tip -> "."
fun build(n : int, acc : ctx<list<int>>) : div list<int>
  if n == 0 then acc ++. Nil else build(n - 1, acc ++ ctx Cons(n, hole))
fun main()
  val c = ctx Cons(nz(1), Cons(nz(2), hole))
  println((c ++. [3]).show)
  println((c ++. [4]).show)
  val d = ctx hole
  println((d ++. [7]).show)
  val e = ctx [nz(1), hole]
  println((e ++. 9).show)
  println((e ++. 8).show)
  val f = c ++ ctx Cons(nz(5), hole)
  println((f ++. Nil).show)
  val b = ctx Bin(Bin(Tip, nz(1), hole), nz(2), Bin(Tip, nz(3), Tip))
  println(depth(b ++. Tip)); println(depth(b ++. Bin(Tip, 9, Tip)))
  println(build(100000, ctx hole).length)
  println(build(100000, ctx hole).sum)
  val j = ctx (Cons(1, (hole)))
  println((j ++. []).show)
"#,
        "e1\ne2\n[1,2,3]\n[1,2,4]\n[7]\ne1\n[1,9]\n[1,8]\ne5\n[1,2,5]\ne1\ne2\ne3\n((.1.)2(.3.))\n((.1(.9.))2(.3.))\n100000\n5000050000\n[1]\n",
    );
    assert_prints(
        r#"type pt
  Pt(x : int, y : list<int>)
  Qt
fun main()
  val c = ctx Pt(x = 1, y = hole)
  match c ++. [3]
    Pt(_, z) -> println(z.show)
    _ -> ()
"#,
        "[3]\n",
    );
}

#[test]
fn adr0327_i4_i5_list_and_field_patterns() {
    assert_prints(
        r#"struct pt
  x : int
  y : string
  z : int
fun ln(xs : list<int>) : string
  match xs
    [] -> "none"
    [a] -> "one " ++ a.show
    [a, _] -> "two " ++ a.show
    _ -> "many"
fun nested(xs : list<list<int>>) : int
  match xs
    [[a],[b,_]] -> a + b
    [[a,],] -> a
    [[], _] -> 0 - 1
    _ -> 0
fun first([a, b] : list<int>) : exn int
  a * b
fun f1(p : pt) match p
  Pt(z = c, x = a) -> a * 100 + c
fun f2(p : pt) match p
  Pt(a, z = c) -> a * 10 + c
fun f3(p : pt) match p
  Pt(a) -> a
fun f4(p : pt) match p
  Pt -> 1
fun f5(p : maybe<pt>) match p
  Just(value = Pt(y = "q", x = n)) -> n
  Just -> 5
  Nothing -> 6
fun f6(xs : list<int>) match xs
  Cons(tail = Cons(head = h)) -> h
  Cons(tail = t) -> t.length
  _ -> 0
fun main()
  for(0, 3) fn(n) println(ln(list(1, n)))
  println(nested([[1],[2,3]])); println(nested([[4]])); println(nested([[],[1]])); println(nested([]))
  println(first([3, 4]))
  val p = Pt(1, "q", 3)
  println(f1(p)); println(f2(p)); println(f3(p)); println(f4(p)); println(f5(Just(p))); println(f5(Just(Pt(1,"r",2)))); println(f5(Nothing))
  println(f6([1,2])); println(f6([1])); println(f6([]))
  val [u, v] = [8, 9]
  println(u + v)
  val x = 10
  println((val x = 2 in x))
  println(x)
  println((val q = 3 in q + 1))
  val f = ({ println("run"); 3 })
  println(f() + f())
  val k = if x > 3 then { 1 } else { 2 }
  println(k)
  val Pt(y = s) = p
  println(s)
"#,
        "none\none 1\ntwo 1\nmany\n3\n4\n-1\n0\n12\n103\n13\n1\n1\n1\n5\n6\n2\n0\n0\n17\n2\n10\n4\nrun\nrun\n6\n1\nq\n",
    );
}

#[test]
fn adr0327_a4_library_functions() {
    assert_prints(
        r#"import std/os/path
import std/os/flags
struct conf
  help : bool = False
  out : string = ""
fun main()
  val flags = [ Flag("h", ["help"], Bool(fn(c : conf, b) c(help = b)), "show help"), Flag("o", ["out"], Req(fn(c : conf, s) c(out = s), "file"), "output"), Flag("l", ["lev"], Opt(fn(c : conf, s) c(out = s.default("d")), "n"), "level\nmore") ]
  println(usage(flags, "tool"))
  println(path("").string)
  println([5, 3, 9, 1, 2].reverse.show)
  println([1, 2, 3].map(fn(x) x + 1).show)
  match try({ throw("e1") ; 1 })
    Error(e) -> println("err " ++ e.message)
    Ok(x) -> println(x)
"#,
        "tool\n -h        --help      show help\n -o<file>  --out=file  output\n -l[n]     --lev[=n]   level\n                       more\n.\n[2,1,9,3,5]\n[2,3,4]\nerr e1\n",
    );
    assert_prints(
        r#"fun p(s : string, sep : string)
  println(s.split(sep).join("|") ++ " " ++ s.split(sep).length.show)
fun main()
  p("a,b,,c", ",")
  p(",", ",")
  p("aXXbXXX", "XX")
  p("a日b日", "日")
  p("abc", "abcd")
  p("", ",")
  p("a", "")
"#,
        "a|b||c 4\n| 2\na|b|X 3\na|b| 3\nabc 1\n 1\na 1\n",
    );
}

/// `starts-with` of `std/text/parse` tries the other branch of a `pick` after a failure, also one
/// that comes after the `pick` has given a value.
#[test]
fn adr0327_a4_paths_and_parsers_try_every_branch() {
    assert_prints(
        r#"import std/os/path
import std/text/parse
fun show-parse(m : maybe<(string,sslice)>) : string
  match m
    Just((x,rest)) -> x ++ "|" ++ rest.string
    Nothing -> "none"
fun word() : parse string
  (fn() pstring("a")) || (fn() pstring("ab"))
fun full() : parse string
  val w = word()
  eof()
  w
fun three() : parse string
  val x = choose([fn() pstring("x"), fn() pstring("xy"), fn() pstring("xyz")])
  val y = optional("-", fn() pstring("y"))
  char('!')
  x ++ "," ++ y
fun main()
  println(path("/a/b").string)
  println(path("c:/foo/test.txt").string)
  println(path("c:\\foo\\test.txt").string)
  println(path("/foo//./bar/../test.txt").string)
  println(path("a").string)
  println(path("").string)
  println(path("/").string)
  println((path("a") / path("b.txt")).string)
  println("abc".starts-with(word).show-parse)
  println("ab".starts-with(full).show-parse)
  println("abc".starts-with(full).show-parse)
  println("xyz!?".starts-with(three).show-parse)
  println("xy!?".starts-with(three).show-parse)
  println("x!?".starts-with(three).show-parse)
  println("xz!".starts-with(three).show-parse)
  println("aab".starts-with(fn() many(fn() char('a')).string).show-parse)
  println("".starts-with(fn() many(fn() char('a')).string).show-parse)
  println("-12z".starts-with(fn() pint().show).show-parse)
"#,
        r#"/a/b
c:/foo/test.txt
c:/foo/test.txt
/foo/test.txt
a
.
.
a/b.txt
a|bc
ab|
none
xyz,-|?
x,y|?
x,-|?
none
aa|b
|
-12|z
"#,
    );
}

#[test]
fn adr0327_a4_replace_all_replaces_from_the_left() {
    assert_prints(
        r#"fun p(s : string)
  println("[" ++ s ++ "]")
fun main()
  p("abcabc".replace-all("b", "XY"))
  p("abcabc".replace-all("bc", ""))
  p("aaaaa".replace-all("aa", "b"))
  p("aaa".replace-all("a", "aa"))
  p("".replace-all("a", "b"))
  p("".replace-all("", "b"))
  p("abc".replace-all("", "-"))
  p("aé😀b".replace-all("é", "日本"))
  p("aé😀b".replace-all("", "-"))
  p("abc".replace-all("abcd", "x"))
  p("abc".replace-all("abc", "x"))
  p("abc".replace-all("abc", ""))
  p("abc".replace-all("x", "y"))
  p("a.b.c".replace-all(".", "$&"))
  p("dddd".replace-all("dd", "d").replace-all("dd", "ddd"))
"#,
        r#"[aXYcaXYc]
[aa]
[bba]
[aaaaaa]
[]
[]
[abc]
[a日本😀b]
[aé😀b]
[abc]
[x]
[]
[abc]
[a$&b$&c]
[ddd]
"#,
    );
}

#[test]
fn adr0327_i6_errors() {
    for (statement, error) in [
        (
            "with (a, b) <- [(1, 2)].foreach",
            "6:8: unsupported pattern in `with`",
        ),
        (
            "with Just(x) <- [Just(1)].foreach",
            "6:8: unsupported pattern in `with`",
        ),
        ("val c = Cons(1, hole)", "6:19: `hole` outside `ctx`"),
    ] {
        assert_error(statement, error);
    }
    for context in [
        "ctx Cons(1, [])",
        "ctx (hole, hole)",
        "ctx Cons(1, id(hole))",
        "ctx Cons(1, if True then hole else Nil)",
        "ctx Cons(hole, hole)",
        "ctx Cons(1, (val x = hole in x))",
        "ctx Cons(tail = hole, head = 1)",
        "ctx Def(hole)",
        "ctx Def(hole, 1)",
    ] {
        assert_error(
            &format!("val c = {context}"),
            "6:11: `ctx` needs exactly one `hole`, under constructors only",
        );
    }
    for (pattern, error) in [
        ("Pt(q = b)", "7:8: `Pt` has no field `q` left to match"),
        (
            "Pt(x = a, x = b)",
            "7:15: field `x` is matched more than once",
        ),
        ("Pt(b, x = a)", "7:11: `Pt` has no field `x` left to match"),
        ("Pt(x = a, b)", "7:8: `Pt` has no field `x` left to match"),
        (
            "Pt(a, b, c)",
            "7:5: `Pt` has 2 fields, but 3 patterns are written",
        ),
    ] {
        assert_error(&format!("match Pt(1, 2)\n    {pattern} -> ()"), error);
    }
}

fn assert_error(statement: &str, error: &str) {
    let source = format!(
        "struct pt\n  x : int\n  y : int\nstruct def(l : list<int>, n : int = 1)\nfun main()\n  {statement}\n  ()\n"
    );
    assert_eq!(
        compile(&source).expect_err(statement),
        format!("main.kk:{error}")
    );
}
