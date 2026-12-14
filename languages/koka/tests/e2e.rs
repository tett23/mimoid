use mimoid_koka::lower::compile_source;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

const KOKA_OFFICIAL: &str = r#"module kokaofficial
import std/num/float64

pub fun tak(x: int, y: int, z: int): div int
  if y >= x then z
  else tak(tak(x - 1, y, z), tak(y - 1, z, x), tak(z - 1, x, y))

fun is-safe(col: int, delta: int, placed: list<int>): int
  match placed
    Nil -> 1
    Cons(q, rest) ->
      val d = if q >= col then q - col else col - q
      if q == col || d == delta then 0
      else is-safe(col, delta + 1, rest)

fun search-queens(n: int, row: int, placed: list<int>): div int
  if row == n then 1
  else
    var c := 0
    var total := 0
    while { c < n }
      if is-safe(c, 1, placed) == 1 then
        total := total + search-queens(n, row + 1, Cons(c, placed))
      c := c + 1
    total

pub fun queens-count(n: int): div int
  search-queens(n, 0, Nil)

pub fun sieve-sum(limit: int): <exn,div> int
  var arr := vector(limit + 1, 1)
  var p := 2
  var k := 0
  while { p * p <= limit }
    if arr[p] == 1 then
      k := p * p
      while { k <= limit }
        arr[k] := 0
        k := k + p
    p := p + 1
  var sum := 0
  var q := 2
  while { q <= limit }
    if arr[q] == 1 then
      sum := sum + q
    q := q + 1
  sum

pub fun newton-sqrt(x: float64, g: float64, k: int): div int
  if k == 0 then int(round(g))
  else newton-sqrt(x, 0.5 * (g + x / g), k - 1)

pub fun try-test(x: int): int
  with final ctl throw-exn(exn) 77
  if x < 0 then throw("neg")
  else x * 2

effect emit
  fun emit-val(x: int): ()

effect yield
  ctl yield-val(x: int): int

effect abort
  ctl fail(): int

fun eff-program(): <emit,yield,abort> int
  emit-val(10)
  val a = yield-val(21)
  emit-val(a)
  val b = if a > 100 then fail() else 5
  a + b

pub fun test-effects(): int
  var acc := 0
  val r1 =
    with fun emit-val(x) acc := acc + x
    with ctl yield-val(x) resume(x * 2)
    with ctl fail() -999
    eff-program()
  acc + r1

pub fun main(): <console,exn,div> ()
  val t = tak(18, 12, 6)
  val q = queens-count(8)
  val s = sieve-sum(113)
  val sq = newton-sqrt(2000000000000.0, 2000000000000.0, 25)
  val ex = try-test(-5)
  val ef = test-effects()
  println((t + q + s + sq + ex + ef).show)
"#;

const KOKA_LIB: &str = r#"module kokalib

pub type color
  Red
  Black

pub type rbtree
  Leaf
  Node(col: color, l: rbtree, key: int, value: int, r: rbtree)

pub effect state<a>
  fun sget(): a
  fun sput(x: a): ()

pub fun balance(col: color, l: rbtree, k: int, v: int, r: rbtree): rbtree
  match col
    Black -> match (l, r)
      (Node(Red, Node(Red, a, xk, xv, b), yk, yv, c), d) -> Node(Red, Node(Black, a, xk, xv, b), yk, yv, Node(Black, c, k, v, d))
      (Node(Red, a, xk, xv, Node(Red, b, yk, yv, c)), d) -> Node(Red, Node(Black, a, xk, xv, b), yk, yv, Node(Black, c, k, v, d))
      (a, Node(Red, Node(Red, b, yk, yv, c), zk, zv, d)) -> Node(Red, Node(Black, a, k, v, b), yk, yv, Node(Black, c, zk, zv, d))
      (a, Node(Red, b, yk, yv, Node(Red, c, zk, zv, d))) -> Node(Red, Node(Black, a, k, v, b), yk, yv, Node(Black, c, zk, zv, d))
      _ -> Node(col, l, k, v, r)
    _ -> Node(col, l, k, v, r)

fun ins(t: rbtree, k: int, v: int): rbtree
  match t
    Leaf -> Node(Red, Leaf, k, v, Leaf)
    Node(c, l, tk, tv, r) ->
      if k < tk then balance(c, ins(l, k, v), tk, tv, r)
      elif k > tk then balance(c, l, tk, tv, ins(r, k, v))
      else Node(c, l, k, v, r)

pub fun rb-insert(t: rbtree, k: int, v: int): rbtree
  match ins(t, k, v)
    Leaf -> Leaf
    Node(_, l, kk, vv, r) -> Node(Black, l, kk, vv, r)

pub fun rb-lookup(t: rbtree, k: int, def: int): int
  match t
    Leaf -> def
    Node(_, l, tk, tv, r) ->
      if k < tk then rb-lookup(l, k, def)
      elif k > tk then rb-lookup(r, k, def)
      else tv

pub fun rb-fold-sum(t: rbtree): int
  match t
    Leaf -> 0
    Node(_, l, _, v, r) -> v + rb-fold-sum(l) + rb-fold-sum(r)

pub fun run-containers-state(n: int): div int
  var st-tree := Leaf
  with handler
    fun sget() st-tree
    fun sput(t) st-tree := t
  fun loop(i: int): <div,state<rbtree>> ()
    if i > n then ()
    else
      val cur = sget()
      sput(rb-insert(cur, i * 7 % 19, i * 10))
      loop(i + 1)
  loop(1)
  rb-fold-sum(sget()) + rb-lookup(sget(), 14, 0)
"#;

const KOKA_PARSER: &str = r#"module kokaparser

pub type pres<a>
  POk(v: a, rest: list<int>)
  PErr

fun parse-ws(cs: list<int>): list<int>
  match cs
    Cons(c, rest) -> if c == 32 then parse-ws(rest) else cs
    Nil -> Nil

fun is-digit(c: int): bool
  c >= 48 && c <= 57

fun parse-digits(cs: list<int>, acc: int): (int, list<int>)
  match cs
    Cons(c, rest) ->
      if is-digit(c) then parse-digits(rest, acc * 10 + (c - 48))
      else (acc, cs)
    Nil -> (acc, Nil)

pub fun parse-factor(cs: list<int>): div pres<int>
  val cs1 = parse-ws(cs)
  match cs1
    Cons(c, rest) ->
      if c == 40 then
        match parse-expr-go(rest)
          PErr -> PErr
          POk(v, r1) ->
            match parse-ws(r1)
              Cons(c2, r2) -> if c2 == 41 then POk(v, r2) else PErr
              Nil -> PErr
      elif is-digit(c) then
        val (n, r) = parse-digits(cs1, 0)
        POk(n, r)
      else PErr
    Nil -> PErr

fun parse-term-tail(acc: int, cs: list<int>): div pres<int>
  val cs1 = parse-ws(cs)
  match cs1
    Cons(c, rest) ->
      if c == 42 then
        match parse-factor(rest)
          PErr -> PErr
          POk(rhs, r2) -> parse-term-tail(acc * rhs, r2)
      elif c == 47 then
        match parse-factor(rest)
          PErr -> PErr
          POk(rhs, r2) -> if rhs == 0 then PErr else parse-term-tail(acc / rhs, r2)
      else POk(acc, cs1)
    Nil -> POk(acc, Nil)

fun parse-term(cs: list<int>): div pres<int>
  match parse-factor(cs)
    PErr -> PErr
    POk(lhs, r1) -> parse-term-tail(lhs, r1)

fun parse-expr-tail(acc: int, cs: list<int>): div pres<int>
  val cs1 = parse-ws(cs)
  match cs1
    Cons(c, rest) ->
      if c == 43 then
        match parse-term(rest)
          PErr -> PErr
          POk(rhs, r2) -> parse-expr-tail(acc + rhs, r2)
      elif c == 45 then
        match parse-term(rest)
          PErr -> PErr
          POk(rhs, r2) -> parse-expr-tail(acc - rhs, r2)
      else POk(acc, cs1)
    Nil -> POk(acc, Nil)

fun parse-expr-go(cs: list<int>): div pres<int>
  match parse-term(cs)
    PErr -> PErr
    POk(lhs, r1) -> parse-expr-tail(lhs, r1)

pub fun eval-expr(s: string): <exn,div> int
  val v = s.vector
  var xs := Nil
  var i := v.length - 1
  while { i >= 0 }
    xs := Cons(v[i].int, xs)
    i := i - 1
  match parse-expr-go(xs)
    POk(n, _) -> n
    PErr -> 0
"#;

const KOKA_MAIN: &str = r#"module kokamain
import kokalib
import kokaparser

pub fun main(): <console,exn,div> ()
  val s = run-containers-state(15)
  val e = eval-expr("((12 + 8) * 3 - 6 / 2) + 42")
  println((s * 1000 + e).show)
"#;

#[test]
fn koka_rejects_invalid_syntax() {
    let err = compile_source(Path::new("bad.kk"), "fun broken( = =", true)
        .expect_err("must reject invalid Koka syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn koka_official_e2e() {
    let m = compile_source(Path::new("kokaofficial.kk"), KOKA_OFFICIAL, true)
        .expect("compile kokaofficial");
    assert_e2e_wasm_and_native(&[m], "1416082\n");
}

#[test]
fn koka_multi_module_e2e() {
    let main_m =
        compile_source(Path::new("kokamain.kk"), KOKA_MAIN, true).expect("compile kokamain");
    let lib_m = compile_source(Path::new("kokalib.kk"), KOKA_LIB, false).expect("compile kokalib");
    let prs_m =
        compile_source(Path::new("kokaparser.kk"), KOKA_PARSER, false).expect("compile kokaparser");
    assert_e2e_wasm_and_native(&[main_m, lib_m, prs_m], "1220099\n");
}

#[test]
fn adr0024_i6_koka_nested_match_float_vec_e2e() {
    let lib = r#"module kprobe_lib
import std/num/float64

pub type tree
  LeafT(v: int)
  NodeT(l: tree, r: tree)

pub type col
  Red
  Black

pub type rbt
  Empty
  TNode(c: col, l: rbt, k: int, v: int, r: rbt)

pub fun sum-tree(t: tree): int
  match t
    LeafT(v) -> v
    NodeT(l, r) -> sum-tree(l) + sum-tree(r)

pub fun dbl-vec(): exn float64
  val v = vector(3, 1.5)
  v[0] + v[1] + sqrt(4.0)

pub fun bal(c: col, l: rbt, k: int, v: int, r: rbt): rbt
  match c
    Black -> match (l, r)
      (TNode(Red, TNode(Red, a, xk, xv, b), yk, yv, c2), d) ->
        TNode(Red, TNode(Black, a, xk, xv, b), yk, yv, TNode(Black, c2, k, v, d))
      _ -> TNode(c, l, k, v, r)
    _ -> TNode(c, l, k, v, r)

effect kst<a>
  fun kget(): a
  fun kput(x: a): ()
"#;
    let drv = r#"module kprobe_drv
import kprobe_lib
import std/num/float64

pub fun main()
  val t = NodeT(LeafT(10), NodeT(LeafT(20), LeafT(12)))
  val a = sum-tree(t)
  val b = round(dbl-vec())
  val tr = bal(Black, TNode(Red, TNode(Red, Empty, 1, 10, Empty), 2, 20, Empty), 3, 30, Empty)
  val r = match tr
    TNode(Red, TNode(Black, _, k1, v1, _), k2, v2, TNode(Black, _, k3, v3, _)) ->
      k1 + v1 + k2 + v2 + k3 + v3
    _ -> -1
  var st := 10
  with handler
    fun kget() st
    fun kput(x) st := x
  val s0 = kget()
  kput(s0 + 32)
  val s1 = sqrt(81.0).int
  val f1 = floor(3.9).int + floor(-1.2).int
  val c1 = ceiling(3.1).int + ceiling(-1.9).int
  val a1 = abs(-7) + abs(-2.5).int
  println(a.show ++ " " ++ b.show ++ " " ++ (r + kget()).show ++ " " ++ s1.show ++ " " ++ f1.show ++ " " ++ c1.show ++ " " ++ a1.show)
"#;
    let m_drv = compile_source(Path::new("kprobe_drv.kk"), drv, true).expect("compile kprobe_drv");
    let m_lib = compile_source(Path::new("kprobe_lib.kk"), lib, false).expect("compile kprobe_lib");
    assert_e2e_wasm_and_native(&[m_drv, m_lib], "42 5 108 9 1 3 9\n");
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_assert_unsupported(src: &str, line: usize, col: usize, kind: &str) {
    let err = compile_source(Path::new("adr0051.kk"), src, true)
        .expect_err("must report an unsupported declaration");
    let want = format!("{line}:{col}: unsupported declaration `{kind}`");
    assert!(err.contains(&want), "want `{want}`, got: {err}");
}

fn adr0051_fn_names(src: &str, is_entry: bool) -> Vec<String> {
    let m = compile_source(Path::new("adr0051.kk"), src, is_entry).expect("compile");
    m.funcs.iter().map(|f| f.name.clone()).collect()
}

fn adr0051_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("mimoid_adr0051_koka_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

const ADR0051_A2_SRC: &str = "val answer = 42\n\nfun main()\n  println(1)\n";

#[test]
fn adr0051_i1_top_val_is_reported() {
    adr0051_assert_unsupported(ADR0051_A2_SRC, 1, 5, "ValDecl");
}

#[test]
fn adr0051_i1_extern_is_reported() {
    adr0051_assert_unsupported(
        "extern myputs(s : string) : console ()\n  c \"puts\"\n",
        1,
        1,
        "ExternDecl",
    );
}

#[test]
fn adr0051_i1_unsupported_after_lowered_is_reported() {
    adr0051_assert_unsupported(
        "fun f(x : int) : int\n  x\n\nval answer = 42\n",
        4,
        5,
        "ValDecl",
    );
}

#[test]
fn adr0051_i2_empty_source_is_unchanged() {
    assert_eq!(adr0051_fn_names("", true), Vec::<String>::new());
    assert_eq!(adr0051_fn_names("", false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_no_code_only_source_is_unchanged() {
    let src = "import std/num/float64\n\nalias num = int\n\ntype color\n  Red\n  Blue\n\neffect ask\n  ctl ask() : int\n";
    assert_eq!(adr0051_fn_names(src, false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_existing_e2e_sources_are_unchanged() {
    // Recorded before ADR 0051 was implemented.
    let cases: [(&str, bool, &[&str]); 4] = [
        (
            KOKA_OFFICIAL,
            true,
            &[
                "tak",
                "kokaofficial__is_safe",
                "kokaofficial__search_queens",
                "queens_count",
                "sieve_sum",
                "newton_sqrt",
                "try_test",
                "kokaofficial__eff_program",
                "test_effects",
                "kokaofficial__main",
                "mimoid_entry",
            ],
        ),
        (
            KOKA_LIB,
            false,
            &[
                "balance",
                "kokalib__ins",
                "rb_insert",
                "rb_lookup",
                "rb_fold_sum",
                "kokalib__loop_152",
                "run_containers_state",
            ],
        ),
        (
            KOKA_PARSER,
            false,
            &[
                "kokaparser__parse_ws",
                "kokaparser__is_digit",
                "kokaparser__parse_digits",
                "parse_factor",
                "kokaparser__parse_term_tail",
                "kokaparser__parse_term",
                "kokaparser__parse_expr_tail",
                "kokaparser__parse_expr_go",
                "eval_expr",
            ],
        ),
        (KOKA_MAIN, true, &["kokamain__main", "mimoid_entry"]),
    ];
    for (src, is_entry, want) in cases {
        assert_eq!(adr0051_fn_names(src, is_entry), want);
    }
}

#[test]
fn adr0051_i3_first_of_two_unsupported_is_reported() {
    adr0051_assert_unsupported(
        "val a = 1\n\nextern myputs(s : string) : console ()\n  c \"puts\"\n",
        1,
        5,
        "ValDecl",
    );
    adr0051_assert_unsupported(
        "extern myputs(s : string) : console ()\n  c \"puts\"\n\nval a = 1\n",
        1,
        1,
        "ExternDecl",
    );
}

#[test]
fn adr0051_i4_dump_cst_exits_zero_on_unsupported() {
    let dir = adr0051_tmp_dir("i4");
    let src = dir.join("answer.kk");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-koka"))
        .arg(&src)
        .arg("--dump-cst")
        .output()
        .expect("run mimoid-koka");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("=== CST") && stdout.contains("ValDecl"),
        "stdout: {stdout}"
    );
}

#[test]
fn adr0051_i5_cli_exits_one_without_output() {
    let dir = adr0051_tmp_dir("i5");
    let src = dir.join("answer.kk");
    let obj = dir.join("answer.o");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-koka"))
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .args(["--emit", "obj"])
        .output()
        .expect("run mimoid-koka");
    assert_eq!(out.status.code(), Some(1));
    assert!(!obj.exists(), "output file must not be created");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let want = format!(
        "koka: {}:1:5: unsupported declaration `ValDecl`",
        src.display()
    );
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}
