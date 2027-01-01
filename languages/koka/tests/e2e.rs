use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::{FRONTEND, collect_interface, compile_source, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_without_and_with_optimization,
};
use mimoid_lang_common::names::NameEnv;
use std::path::Path;

/// Compile `(file name, source)` inputs as one program; the first is the entry.
fn compile_all(inputs: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let inputs: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs)
}

fn assert_program_prints(inputs: &[(&str, &str)], expected: &str) {
    let mods = compile_all(inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// Compile one input on its own, as an entry or not.
fn compile_one(path: &str, src: &str, is_entry: bool) -> Result<FrontendCoreModule, String> {
    let path = Path::new(path);
    let cst = parse(src)?;
    let env = NameEnv::from_interfaces(&[collect_interface(path, &cst, 0)?]);
    compile_source(path, &cst, 0, is_entry, &env)
}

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
    let err =
        compile_all(&[("bad.kk", "fun broken( = =")]).expect_err("must reject invalid Koka syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn koka_official_e2e() {
    assert_program_prints(&[("kokaofficial.kk", KOKA_OFFICIAL)], "1416082\n");
}

#[test]
fn koka_multi_module_e2e() {
    assert_program_prints(
        &[
            ("kokamain.kk", KOKA_MAIN),
            ("kokalib.kk", KOKA_LIB),
            ("kokaparser.kk", KOKA_PARSER),
        ],
        "1220099\n",
    );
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
    assert_program_prints(
        &[("kprobe_drv.kk", drv), ("kprobe_lib.kk", lib)],
        "42 5 108 9 1 3 9\n",
    );
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_fn_names(src: &str, is_entry: bool) -> Vec<String> {
    let m = compile_one("adr0051.kk", src, is_entry).expect("compile");
    m.funcs.iter().map(|f| f.name.clone()).collect()
}

fn adr0051_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("mimoid_adr0051_koka_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

// ADR 0107 lowers `ExternDecl` and ADR 0115 allows effectful `val` without `main`;
// use an unresolved identifier in a program with a `val` for CLI/dump-cst error checks.
const ADR0051_A2_SRC: &str = "val x = 1\n\nfun helper()\n  missing_ident\n";

#[test]
fn adr0051_i1_top_val_is_reported() {
    let err = compile_all(&[("adr0051.kk", ADR0051_A2_SRC)])
        .expect_err("unresolved expression must be rejected");
    assert!(err.contains("unresolved name"), "got: {err}");
}

#[test]
fn adr0051_i1_extern_is_lowered_per_adr0107() {
    let names = adr0051_fn_names(
        "extern myputs(s : string) : console ()\n  c \"puts\"\n",
        false,
    );
    assert!(names.iter().any(|n| n.ends_with("myputs")));
}

#[test]
fn adr0051_i1_extern_import_after_lowered_is_ignored_per_adr0107() {
    let names = adr0051_fn_names(
        "fun f(x : int) : int\n  x\n\nextern import\n  c file \"answer.h\"\n",
        false,
    );
    assert!(names.iter().any(|n| n.ends_with("f")));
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
    // Recorded before ADR 0051 was implemented. ADR 0052 qualifies every top-level function
    // with the module path (public ones too) and the names the lowering generates with the
    // module path and the input index (`kokalib__1f0_`); the functions and their order are
    // unchanged. The entry source that imports other files is compiled with them.
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], bool, &'a [&'a str]);
    let cases: [Case; 4] = [
        (
            KOKA_OFFICIAL,
            &[],
            true,
            &[
                "kokaofficial__tak",
                "kokaofficial__0is_mnsafe",
                "kokaofficial__0search_mnqueens",
                "kokaofficial__0queens_mncount",
                "kokaofficial__0sieve_mnsum",
                "kokaofficial__0newton_mnsqrt",
                "kokaofficial__0try_mntest",
                "kokaofficial__0eff_mnprogram",
                "kokaofficial__0test_mneffects",
                "kokaofficial__main",
                "mimoid_entry",
            ],
        ),
        (
            KOKA_LIB,
            &[],
            false,
            &[
                "kokalib__balance",
                "kokalib__ins",
                "kokalib__0rb_mninsert",
                "kokalib__0rb_mnlookup",
                "kokalib__0rb_mnfold_mnsum",
                "kokalib__1f0_loop_152",
                "kokalib__0run_mncontainers_mnstate",
            ],
        ),
        (
            KOKA_PARSER,
            &[],
            false,
            &[
                "kokaparser__0parse_mnws",
                "kokaparser__0is_mndigit",
                "kokaparser__0parse_mndigits",
                "kokaparser__0parse_mnfactor",
                "kokaparser__0parse_mnterm_mntail",
                "kokaparser__0parse_mnterm",
                "kokaparser__0parse_mnexpr_mntail",
                "kokaparser__0parse_mnexpr_mngo",
                "kokaparser__0eval_mnexpr",
            ],
        ),
        (
            KOKA_MAIN,
            &[("kokalib.kk", KOKA_LIB), ("kokaparser.kk", KOKA_PARSER)],
            true,
            &["kokamain__main", "mimoid_entry"],
        ),
    ];
    for (src, deps, is_entry, want) in cases {
        let names = if deps.is_empty() {
            adr0051_fn_names(src, is_entry)
        } else {
            let mut inputs = vec![("adr0051.kk", src)];
            inputs.extend_from_slice(deps);
            let mods = compile_all(&inputs).expect("compile");
            mods[0].funcs.iter().map(|f| f.name.clone()).collect()
        };
        assert_eq!(names, want);
    }
}

#[test]
fn adr0051_i3_extern_decls_lower_per_adr0107() {
    let names = adr0051_fn_names(
        "extern import\n  c file \"a.h\"\n\nextern myputs(s : string) : console ()\n  c \"puts\"\n",
        false,
    );
    assert!(names.iter().any(|n| n.ends_with("myputs")));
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
        "koka: {}:4:3: unresolved name `missing_ident`",
        src.display()
    );
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

// ADR 0052: module-qualified symbols and `import` resolution.

const ADR0052_UTIL: &str = "pub fun f(x : int) : int\n  x + 1\n";

fn adr0052_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("mimoid_adr0052_koka_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn adr0052_assert_error(inputs: &[(&str, &str)], want: &str) {
    let err = compile_all(inputs).expect_err("must be rejected");
    assert!(err.contains(want), "want `{want}`, got: {err}");
}

fn adr0052_fn_names(mods: &[FrontendCoreModule]) -> Vec<&str> {
    mods.iter()
        .flat_map(|m| m.funcs.iter())
        .map(|f| f.name.as_str())
        .collect()
}

#[test]
fn adr0052_i1_same_named_functions_and_lambdas_in_two_modules_link() {
    assert_program_prints(
        &[
            (
                "main.kk",
                "import a\nimport b\n\nfun main()\n  println(a/f(1))\n  println(b/f(10))\n",
            ),
            ("a.kk", "pub fun f(x : int) : int\n  (fn(y) y + 1)(x)\n"),
            ("b.kk", "pub fun f(x : int) : int\n  (fn(y) y * 2)(x)\n"),
        ],
        "2\n20\n",
    );
}

#[test]
fn adr0052_i1_generated_names_are_qualified_by_module_and_input_index() {
    let mods = compile_all(&[
        ("main.kk", "import a\n\nfun main()\n  println(a/f(1))\n"),
        ("a.kk", "pub fun f(x : int) : int\n  (fn(y) y + 1)(x)\n"),
    ])
    .expect("compile");
    let names = adr0052_fn_names(&mods);
    assert!(names.contains(&"a__f"), "{names:?}");
    assert!(names.contains(&"main__main"), "{names:?}");
    assert!(names.contains(&"mimoid_entry"), "{names:?}");
    assert!(
        names.iter().any(|n| n.starts_with("a__1f1__lam_")),
        "{names:?}"
    );
}

#[test]
fn adr0052_i1_module_header_qualifies_public_functions() {
    let lib = "module my/core/list\n\npub fun map-one(x : int) : int\n  hidden(x) + 1\n\nfun hidden(x : int) : int\n  x\n";
    let mods = compile_all(&[
        (
            "main.kk",
            "import my/core/list\n\nfun main()\n  println(map-one(1))\n  println(list/map-one(2))\n  println(my/core/list/map-one(3))\n",
        ),
        ("list.kk", lib),
    ])
    .expect("compile");
    let names = adr0052_fn_names(&mods);
    assert!(names.contains(&"my__core__list__0map_mnone"), "{names:?}");
    assert!(names.contains(&"my__core__list__hidden"), "{names:?}");
    assert!(!names.contains(&"_0map_mnone"), "{names:?}");
    assert_e2e_wasm_and_native(&mods, "2\n3\n4\n");
}

#[test]
fn adr0052_i1_effect_operations_of_imported_effects_are_handled() {
    let util = "pub effect ask\n  fun ask-int() : int\n\npub fun twice() : ask int\n  ask-int() + ask-int()\n";
    assert_program_prints(
        &[
            (
                "main.kk",
                "import util\n\nfun main()\n  with fun ask-int() 21\n  println(twice())\n",
            ),
            ("util.kk", util),
        ],
        "42\n",
    );
}

const ADR0052_CTOR_A: &str = "pub type ta\n  T(x : int)\n\npub fun get(v : ta) : int\n  match v\n    T(x) -> x\n\npub fun make(x : int) : ta\n  T(x)\n";
const ADR0052_CTOR_B: &str = "pub type ub\n  T(x : int, y : int)\n\npub fun get(v : ub) : int\n  match v\n    T(x, y) -> x + y\n\npub fun make(x : int, y : int) : ub\n  T(x, y)\n";

#[test]
fn adr0052_i2_same_named_constructors_with_different_arity_are_distinguished() {
    let main = "import a\nimport b\n\nfun ta(v)\n  match v\n    a/T(x) -> x\n\nfun tb(v)\n  match v\n    b/T(x, y) -> x * 10 + y\n\nfun main()\n  println(a/get(a/make(1)) + b/get(b/make(2, 3)))\n  println(ta(a/T(5)))\n  println(tb(b/T(1, 2)))\n";
    assert_program_prints(
        &[
            ("main.kk", main),
            ("a.kk", ADR0052_CTOR_A),
            ("b.kk", ADR0052_CTOR_B),
        ],
        "6\n5\n12\n",
    );
}

#[test]
fn adr0052_i2_constructor_tags_are_qualified_and_builtins_fixed() {
    let mods = compile_all(&[
        (
            "main.kk",
            "import a\n\nfun main()\n  println(a/get(a/make(1)))\n",
        ),
        ("a.kk", ADR0052_CTOR_A),
        ("b.kk", ADR0052_CTOR_B),
    ])
    .expect("compile");
    let ctor = |m: &FrontendCoreModule, name: &str| {
        m.ctors
            .iter()
            .find(|c| c.name == name)
            .map(|c| (c.tag, c.arity))
    };
    let a = ctor(&mods[1], "a__T").expect("a__T");
    let b = ctor(&mods[2], "b__T").expect("b__T");
    assert_eq!(a.1, 1);
    assert_eq!(b.1, 2);
    assert_ne!(a.0, b.0);
    for m in &mods {
        assert!(ctor(m, "T").is_none());
        assert_eq!(ctor(m, "Nil"), Some((100, 0)));
        assert_eq!(ctor(m, "Cons"), Some((101, 2)));
        assert_eq!(ctor(m, "Nothing"), Some((102, 0)));
        assert_eq!(ctor(m, "Just"), Some((103, 1)));
        assert_eq!(ctor(m, "_Tuple2"), Some((104, 2)));
    }
}

#[test]
fn adr0052_i3_unresolved_function_reports_line_and_column() {
    adr0052_assert_error(
        &[("main.kk", "fun main()\n  println(g(1))\n")],
        "main.kk:2:11: unresolved name `g`",
    );
}

#[test]
fn adr0052_i3_reference_to_another_file_alone_is_unresolved() {
    adr0052_assert_error(
        &[("main.kk", "import util\n\nfun main()\n  println(f(41))\n")],
        "main.kk:1:1: unknown module `util`",
    );
    adr0052_assert_error(
        &[("main.kk", "fun main()\n  println(f(41))\n")],
        "main.kk:2:11: unresolved name `f`",
    );
    adr0052_assert_error(
        &[("main.kk", "fun main()\n  println(util/f(41))\n")],
        "main.kk:2:11: unresolved name `util/f`",
    );
}

#[test]
fn adr0052_i3_unresolved_qualified_name_and_value_are_reported() {
    adr0052_assert_error(
        &[
            (
                "main.kk",
                "import util\n\nfun main()\n  println(util/g(41))\n",
            ),
            ("util.kk", ADR0052_UTIL),
        ],
        "main.kk:4:11: unresolved name `util/g`",
    );
    adr0052_assert_error(
        &[("main.kk", "fun main()\n  println(y)\n")],
        "main.kk:2:11: unresolved name `y`",
    );
}

#[test]
fn adr0052_i3_unresolved_constructor_is_reported() {
    adr0052_assert_error(
        &[(
            "main.kk",
            "fun main()\n  match Foo(1)\n    _ -> println(1)\n",
        )],
        "main.kk:2:9: unresolved name `Foo`",
    );
    adr0052_assert_error(
        &[(
            "main.kk",
            "fun main()\n  match 1\n    Foo -> println(1)\n    _ -> println(2)\n",
        )],
        "main.kk:3:5: unresolved name `Foo`",
    );
}

#[test]
fn adr0052_i3_unresolved_name_inside_match_arm_is_reported() {
    adr0052_assert_error(
        &[("main.kk", "fun main()\n  match 1\n    _ -> println(g(1))\n")],
        "main.kk:3:18: unresolved name `g`",
    );
    adr0052_assert_error(
        &[(
            "main.kk",
            "fun main()\n  val (a, b) = (1, 2)\n  println(g(a + b))\n",
        )],
        "main.kk:3:11: unresolved name `g`",
    );
}

#[test]
fn adr0052_i3_standard_library_imports_are_skipped_but_not_guessed() {
    assert_program_prints(
        &[(
            "main.kk",
            "import std/num/float64\n\nfun main()\n  println(sqrt(4.0).int)\n",
        )],
        "2\n",
    );
    // ADR 0058 embeds `std/num/float64`; `std/text/regex` stays a skipped import.
    adr0052_assert_error(
        &[(
            "main.kk",
            "import std/text/regex\n\nfun main()\n  println(cos(0.0).int)\n",
        )],
        "main.kk:4:11: unresolved name `cos`",
    );
}

#[test]
fn adr0052_i3_cli_reports_unresolved_name_with_file() {
    let dir = adr0052_tmp_dir("i3_cli");
    let src = dir.join("main.kk");
    let obj = dir.join("main.o");
    std::fs::write(&src, "fun main()\n  println(g(1))\n").expect("write source");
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
    let want = format!("koka: {}:2:11: unresolved name `g`", src.display());
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

#[test]
fn adr0052_i4_order_of_non_entry_inputs_does_not_change_output() {
    let main = "import x\nimport y\nimport z\n\nfun main()\n  println(x/f(1) + y/g(2) + z/f(3))\n";
    let x = ("x.kk", "pub fun f(n : int) : int\n  n * 100\n");
    let y = (
        "y.kk",
        "import z\n\npub fun g(n : int) : int\n  z/f(n) + 1\n",
    );
    let z = ("z.kk", "pub fun f(n : int) : int\n  n * 1000\n");
    let orders = [
        [x, y, z],
        [x, z, y],
        [y, x, z],
        [y, z, x],
        [z, x, y],
        [z, y, x],
    ];
    for order in orders {
        let mut inputs = vec![("main.kk", main)];
        inputs.extend_from_slice(&order);
        assert_program_prints(&inputs, "5101\n");
    }
}

#[test]
fn adr0052_i5_a2_import_brings_public_function() {
    assert_program_prints(
        &[
            ("main.kk", "import util\n\nfun main()\n  println(f(41))\n"),
            ("util.kk", ADR0052_UTIL),
        ],
        "42\n",
    );
}

#[test]
fn adr0052_i5_qualified_and_aliased_references() {
    assert_program_prints(
        &[
            (
                "main.kk",
                "import util\n\nfun main()\n  println(util/f(41))\n",
            ),
            ("util.kk", ADR0052_UTIL),
        ],
        "42\n",
    );
    assert_program_prints(
        &[
            (
                "main.kk",
                "import u = util\n\nfun main()\n  println(u/f(41))\n",
            ),
            ("util.kk", ADR0052_UTIL),
        ],
        "42\n",
    );
}

#[test]
fn adr0052_i5_same_module_definition_shadows_import() {
    assert_program_prints(
        &[
            (
                "main.kk",
                "import util\n\nfun f(x : int) : int\n  x * 2\n\nfun main()\n  println(f(41))\n",
            ),
            ("util.kk", ADR0052_UTIL),
        ],
        "82\n",
    );
}

#[test]
fn adr0052_i5_local_function_shadows_import() {
    assert_program_prints(
        &[
            (
                "main.kk",
                "import util\n\nfun main()\n  fun f(x : int) : int\n    x + 100\n  println(f(41))\n",
            ),
            ("util.kk", ADR0052_UTIL),
        ],
        "141\n",
    );
}

#[test]
fn adr0052_i6_two_imports_of_the_same_name_are_ambiguous() {
    adr0052_assert_error(
        &[
            (
                "main.kk",
                "import a\nimport b\n\nfun main()\n  println(f(1))\n",
            ),
            ("a.kk", "pub fun f(x : int) : int\n  x + 1\n"),
            ("b.kk", "pub fun f(x : int) : int\n  x + 2\n"),
        ],
        "main.kk:5:11: ambiguous name `f`",
    );
}

#[test]
fn adr0052_i6_ambiguous_name_used_qualified_is_accepted() {
    assert_program_prints(
        &[
            (
                "main.kk",
                "import a\nimport b\n\nfun main()\n  println(a/f(1) + b/f(1))\n",
            ),
            ("a.kk", "pub fun f(x : int) : int\n  x + 1\n"),
            ("b.kk", "pub fun f(x : int) : int\n  x + 2\n"),
        ],
        "5\n",
    );
}

#[test]
fn adr0052_i7_non_pub_names_are_not_visible_to_other_modules() {
    let util = "module util\n\ntype tc\n  T(x : int)\n\nfun g(x : int) : int\n  x\n";
    adr0052_assert_error(
        &[
            ("main.kk", "import util\n\nfun main()\n  println(g(1))\n"),
            ("util.kk", util),
        ],
        "main.kk:4:11: unresolved name `g`",
    );
    adr0052_assert_error(
        &[
            (
                "main.kk",
                "import util\n\nfun main()\n  println(util/g(1))\n",
            ),
            ("util.kk", util),
        ],
        "main.kk:4:11: unresolved name `util/g`",
    );
    adr0052_assert_error(
        &[
            (
                "main.kk",
                "import util\n\nfun main()\n  match T(1)\n    _ -> println(1)\n",
            ),
            ("util.kk", util),
        ],
        "main.kk:4:9: unresolved name `T`",
    );
}

// ADR 0061: overloads and implicit parameters are selected by type.

const ADR0061_TAGS: &str =
    "fun int/tag(x : int) : string { \"i\" }\nfun bool/tag(b : bool) : string { \"b\" }\n";

#[test]
fn adr0061_i1_locally_qualified_overload_is_selected_by_argument_type() {
    let main = format!("{ADR0061_TAGS}\nfun main()\n  println(tag(1) ++ tag(True))\n");
    assert_program_prints(&[("main.kk", &main)], "ib\n");
}

#[test]
fn adr0061_i2_two_fitting_overloads_are_ambiguous() {
    adr0052_assert_error(
        &[
            (
                "main.kk",
                "import a\nimport b\n\nfun main()\n  println(f(1))\n",
            ),
            ("a.kk", "pub fun f(x : int) : int\n  x + 1\n"),
            ("b.kk", "pub fun f(y : int) : int\n  y * 2\n"),
        ],
        "main.kk:5:11: ambiguous name `f`",
    );
}

#[test]
fn adr0061_i2_no_fitting_overload_is_reported() {
    adr0052_assert_error(
        &[(
            "main.kk",
            "fun f(x : int) : int\n  x + 1\n\nfun main()\n  println(f(\"a\"))\n",
        )],
        "main.kk:5:11: no overload of `f` for `(string) -> _`",
    );
}

#[test]
fn adr0061_i3_implicit_tag_is_selected_by_element_type() {
    let main = format!(
        "{ADR0061_TAGS}fun first-tag(xs : list<a>, ?tag : a -> string) : string {{ match xs {{ Cons(x, _) -> tag(x); Nil -> \"\" }} }}\n\nfun main()\n  println([1,2].first-tag ++ [True].first-tag)\n"
    );
    assert_program_prints(&[("main.kk", &main)], "ib\n");
}

#[test]
fn adr0061_i4_dot_selection_selects_like_a_call() {
    let main = format!(
        "{ADR0061_TAGS}\nfun main()\n  println(1.tag ++ tag(1) ++ True.tag ++ tag(True))\n"
    );
    assert_program_prints(&[("main.kk", &main)], "iibb\n");
}

#[test]
fn adr0061_i5_qualified_name_selects_only_its_qualifier() {
    adr0052_assert_error(
        &[
            (
                "main.kk",
                "import a\nimport b\n\nfun main()\n  println(b/f(1))\n",
            ),
            ("a.kk", "pub fun f(x : int) : int { x + 1 }\n"),
            ("b.kk", "pub fun f(x : string) : int { 0 }\n"),
        ],
        "main.kk:5:11: no overload of `b/f` for `(int) -> _`",
    );
}

#[test]
fn adr0061_i3_implicit_arguments_are_selected_recursively() {
    let main = "fun int/sh(x : int) : string { \"i\" }\nfun list/sh(xs : list<a>, ?sh : a -> string) : string { match xs { Cons(x, _) -> \"[\" ++ sh(x) ++ \"]\"; Nil -> \"[]\" } }\n\nfun main()\n  println(sh([[1]]) ++ sh(2) ++ [3].sh(?sh = int/sh))\n";
    assert_program_prints(&[("main.kk", main)], "[[i]]i[i]\n");
}

#[test]
fn adr0061_i3_implicit_selection_stops_at_the_depth_limit() {
    adr0052_assert_error(
        &[(
            "main.kk",
            "fun loop/f(x : int, ?f : int -> string) : string { f(x) }\n\nfun main()\n  println(f(1))\n",
        )],
        "main.kk:4:11: implicit parameter `?f` is nested deeper than 8",
    );
}

#[test]
fn adr0061_i1_overloaded_function_value_argument_is_deferred() {
    assert_program_prints(
        &[(
            "main.kk",
            "fun main()\n  ['a', 'b'].map(string).join.println\n",
        )],
        "ab\n",
    );
}

#[test]
fn adr0061_i1_lambda_argument_body_disambiguates_overloads() {
    let main = r#"type box-a { BoxA(x : int) }
type box-b { BoxB(x : string) }
fun a/wrap(s : string, f : int -> string) : string { f(42) }
fun b/wrap(s : string, f : string -> string) : string { f(s) }
fun use-a(b : box-a) : string { "a" }

fun main()
  println(wrap("hi", fn(p) use-a(BoxA(p))))
"#;
    assert_program_prints(&[("main.kk", main)], "a\n");
}

#[test]
fn adr0061_i3_operator_implicit_parameter_is_bound_and_called() {
    let main = r#"fun contains(xs : list<a>, y : a, ?(==) : (a, a) -> bool) : bool
  match xs
    Nil -> False
    Cons(x, rest) -> if x == y then True else contains(rest, y)

fun apply-eq(x : a, y : a, ?(==) : (a, a) -> bool) : bool
  val f = (==)
  f(x, y)

fun main()
  println(["a", "b"].contains("b").show ++ " " ++ ["a", "b"].contains("c").show ++ " " ++ [1, 2].contains(2, ?(==) = fn(x, y) False).show ++ " " ++ apply-eq("x", "x").show)
"#;
    assert_program_prints(&[("main.kk", main)], "True False False True\n");
}

#[test]
fn adr0061_i3_locally_qualified_implicit_overloads_and_bypass() {
    let main = r#"fun int/sh(x : int) : string { "I" }
fun bool/sh(b : bool) : string { "B" }
fun string/sh(s : string) : string { s }
fun default/obj/sh(x : a, ?show : a -> string) : string { x.show }

fun default/pair/sh(x : a, y : b, ?a/sh : a -> string, ?b/sh : b -> string) : string
  sh(x) ++ ":" ++ sh(y)

fun join-sh(xs : list<a>, sep : string, ?sh : a -> string) : string
  var acc := ""
  xs.foreach fn(x)
    if acc != "" then acc := acc ++ sep.sh
    acc := acc ++ x.sh
  acc

fun main()
  println(sh(1, True) ++ " " ++ [True, False].join-sh(","))
"#;
    assert_program_prints(&[("main.kk", main)], "I:B B,B\n");
}

#[test]
fn adr0061_i3_value_implicit_parameter_shadows_and_resolves() {
    let main = r#"struct monoid<a>
  one : a
  combine : (a, a) -> a

val int/add/monoid : monoid<int> = Monoid(0, (+))
val list/app/monoid : monoid<list<a>> = Monoid([], (++))

fun use-monoid(x : a, ?monoid : monoid<a>) : a
  (monoid.combine)(monoid.one, x)

fun main()
  println(use-monoid(7).show ++ " " ++ use-monoid([1, 2]).length.show)
"#;
    assert_program_prints(&[("main.kk", main)], "7 2\n");
}

// ADR 0058: the standard library is compiled from the embedded Koka sources, `extern`s are
// replaced by mimoid operations, and top-level `val`s are evaluated once at the start.

/// Compile and run `main` natively; return the exit status and the standard output.
fn adr0058_run_native(inputs: &[(&str, &str)]) -> (bool, String) {
    let mods = compile_all(inputs).expect("compile program");
    let linked = mimoid::link_frontend_modules(&mods).expect("link");
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0058_{}_{}",
        std::process::id(),
        ADR0058_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let exe = dir.join("main");
    let target = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        mimoid::TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        mimoid::TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        mimoid::TargetTriple::X86_64UnknownLinuxGnu
    };
    mimoid_lang_common::cli::compile_to_host_native_exe(&linked, target, true, &exe)
        .expect("compile native exe");
    let out = mimoid_lang_common::busy_exe::output(&mut std::process::Command::new(&exe));
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

static ADR0058_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[test]
fn adr0058_i1_take_and_show_come_from_std_core() {
    assert_program_prints(
        &[("main.kk", "fun main()\n  [1,2,3].take(2).show.println\n")],
        "[1,2]\n",
    );
}

#[test]
fn adr0058_i1_finally_runs_after_the_action() {
    assert_program_prints(
        &[(
            "main.kk",
            "fun main()\n  finally({ println(\"b\") }) { println(\"a\") }\n",
        )],
        "a\nb\n",
    );
}

#[test]
fn adr0058_i2_int64_addition_overflow_wraps_like_koka_c() {
    assert_program_prints(
        &[(
            "main.kk",
            "import std/num/int64\n\nfun main()\n  println((9223372036854775807.int64 + 1.int64).show)\n",
        )],
        "-9223372036854775808\n",
    );
}

#[test]
fn adr0058_i2_int_beyond_2_pow_4096_is_exact() {
    let (ok, out) = adr0058_run_native(&[(
        "main.kk",
        // A literal beyond 64 bits makes the integer exact (`docs/specifications.md`).
        "fun dbl(x : int, i : int) : int\n  if i == 0 then x else dbl(x * 2, i - 1)\n\nfun main()\n  println(\"a\")\n  if dbl(18446744073709551616, 4097) / dbl(1, 4096) == 36893488147419103232 then println(\"b\")\n",
    )]);
    assert!(ok && out == "a\nb\n", "ok={ok} out={out:?}");
}

#[test]
fn adr0058_i2_tabled_operations_match_koka_c_at_the_boundaries() {
    // Each line is the result of the Koka C implementation (`kk_*` of koka-lang/koka 6ae3355).
    let main = r#"import std/num/int64
import std/num/int32
import std/num/float64

fun main()
  println(abs(0).show ++ " " ++ abs(-5).show ++ " " ++ pow(2, 10).show ++ " " ++ pow(-3, 3).show)
  println(divmod(-7, 2).fst.show ++ " " ++ divmod(-7, 2).snd.show ++ " " ++ divmod(7, -2).fst.show)
  println(is-odd(-3).show ++ " " ++ is-zero(0).show ++ " " ++ (-12).count-digits.show)
  println((0.int64 - 1.int64).show ++ " " ++ (9223372036854775807.int64 * 2.int64).show)
  println((2147483647.int32 + 1.int32).show ++ " " ++ 10000000000.int32.show)
  println(sqrt(81.0).int.show ++ " " ++ floor(-1.5).int.show ++ " " ++ ceiling(-1.5).int.show ++ " " ++ round(2.5).int.show ++ " " ++ abs(-2.0).int.show)
  println("abc".count.show ++ " " ++ "".count.show ++ " " ++ "ab".vector.length.show)
"#;
    assert_program_prints(
        &[("main.kk", main)],
        "0 5 1024 -27\n-4 1 -3\nTrue True 2\n-1 -2\n-2147483648 2147483647\n9 -2 -1 2 2\n3 0 2\n",
    );
}

#[test]
fn adr0058_i3_module_with_an_untabled_extern_loads_when_it_is_not_called() {
    assert_program_prints(
        &[(
            "main.kk",
            "import std/num/float64\n\nfun main()\n  println(1)\n",
        )],
        "1\n",
    );
}

#[test]
fn adr0058_i3_call_of_an_untabled_extern_traps_at_runtime() {
    let mods = compile_all(&[(
        "main.kk",
        "import std/num/float64\n\nfun main()\n  println(cos(0.0).int)\n",
    )])
    .expect("ADR 0107: untabled extern lowers to lazy-error stub");
    mimoid_lang_common::harness::assert_e2e_wasm_and_native_traps(
        &mods,
        "unsupported extern `std/num/float64/cos`",
    );
}

#[test]
fn adr0058_i4_input_module_shadows_the_embedded_one() {
    let list = "module std/core/list\n\npub fun take(xs : list<int>, n : int) : int\n  42\n";
    assert_program_prints(
        &[
            ("main.kk", "fun main()\n  println(take([1,2,3], 2))\n"),
            ("list.kk", list),
        ],
        "42\n",
    );
}

#[test]
fn adr0058_i5_top_level_val_is_evaluated_once_before_main() {
    assert_program_prints(
        &[(
            "main.kk",
            "import std/core/unsafe\n\nval c = unsafe-total { println(\"x\"); 1 }\n\nfun main()\n  println(\"m\")\n  println(c + c)\n",
        )],
        "x\nm\n2\n",
    );
}

#[test]
fn adr0058_i5_unused_top_level_val_is_evaluated() {
    assert_program_prints(
        &[(
            "main.kk",
            "import std/core/unsafe\n\nval d = unsafe-total { println(\"y\"); 2 }\n\nfun main()\n  println(\"m\")\n",
        )],
        "y\nm\n",
    );
}

#[test]
fn adr0058_i5_a_function_that_the_entry_does_not_reach_may_read_a_val() {
    let mods = compile_all(&[(
        "main.kk",
        "val k = 10\nval unread = k + 1\n\nfun unused() k + 1\n\nfun unused-too() unused() + unread\n\nfun main()\n  println(\"a\")\n",
    )])
    .expect("compile program");
    assert_e2e_without_and_with_optimization(&mods, "a\n");
}

#[test]
fn adr0058_i6_extern_of_an_input_file_lowers_per_adr0107() {
    assert_program_prints(
        &[(
            "main.kk",
            "extern f() : int\n  c \"f\"\n\nfun main()\n  println(1)\n",
        )],
        "1\n",
    );
}

#[test]
fn adr0058_i5_pure_val_without_main_is_computed_where_read() {
    // No `main`: no start to evaluate `j` at, but its right-hand side is pure.
    compile_all(&[(
        "lib.kk",
        "val k = 41\nval j = k + 1\n\npub fun get() : int\n  j\n",
    )])
    .expect("a pure val is computed where it is read");
}

#[test]
fn adr0058_i5_val_with_effects_read_without_main_is_reported() {
    // ADR 0115 allows reading an effectful top-level `val` without `main` (for `--emit obj`).
    compile_all(&[(
        "lib.kk",
        "import std/core/unsafe\n\nval c = unsafe-total { 1 }\n\npub fun get() : int\n  c\n",
    )])
    .expect("effectful val without main is allowed per ADR 0115");
}

#[test]
fn adr0058_i2_int_division_is_euclidean_like_koka() {
    assert_program_prints(
        &[(
            "main.kk",
            "fun main()\n  println((-7) / 2)\n  println((-7) % 2)\n  println(7 / -2)\n  println(7 % -2)\n  println(7 / 0)\n",
        )],
        "-4\n1\n-3\n1\n0\n",
    );
}

#[test]
fn adr0061_i1_multichar_type_params_and_pattern_lambda() {
    let main = r#"fun wrap<elem, rowe::E>(xs : list<(string, elem)>, action : (elem) -> rowe string) : rowe string
  xs.map(fn((k, v)) k ++ "=" ++ action(v)).join(",")

fun main()
  println(wrap([("a", 1), ("b", 2)], fn(n) n.show))
"#;
    assert_program_prints(&[("main.kk", main)], "a=1,b=2\n");
}

#[test]
fn adr0053_a2_int64_list_and_map() {
    assert_program_prints(
        &[(
            "main.kk",
            r#"import std/num/int64

fun assoc-find(xs : list<(string, int64)>, k : string) : maybe<int64>
  match xs
    Nil -> Nothing
    Cons((k0, v), rest) -> if k0 == k then Just(v) else assoc-find(rest, k)

fun main()
  val a = 9223372036854775807.int64
  val b = (-9223372036854775807.int64) - 1.int64
  val c = 34359738376.int64
  val xs = [a, b, c]
  val m = [("a", a), ("b", b), ("c", c)]
  match xs
    Cons(x0, Cons(x1, Cons(x2, Nil))) ->
      println(x0.show ++ " " ++ x1.show ++ " " ++ x2.show)
    _ -> println("bad")
  match (assoc-find(m, "a"), assoc-find(m, "b"), assoc-find(m, "c"))
    (Just(va), Just(vb), Just(vc)) ->
      println(va.show ++ " " ++ vb.show ++ " " ++ vc.show)
    _ -> println("bad")
"#,
        )],
        "9223372036854775807 -9223372036854775808 34359738376\n9223372036854775807 -9223372036854775808 34359738376\n",
    );
}

#[test]
fn adr0067_i5_unknown_exact_int_ops() {
    assert_program_prints(
        &[(
            "main.kk",
            r#"type box<a>
  Box(v : a)

fun poly-id(x)
  x

fun check-val(x : int) : string
  val y = match Box(poly-id(x))
    Box(v) -> v
  val m = match y
    0 -> "z"
    1 -> "one"
    2 -> "two"
    _ -> "other"
  (y + 1).show ++ ":" ++ y.is-zero.show ++ ":" ++ y.is-odd.show ++ ":" ++ m

fun main()
  println(check-val(0))
  println(check-val(1))
  println(check-val(2))
  println(check-val(-4611686018427387904))
  println(check-val(4611686018427387904))
  println(check-val(18446744073709551616))
"#,
        )],
        "1:True:False:z\n\
         2:False:True:one\n\
         3:False:False:two\n\
         -4611686018427387903:False:False:other\n\
         4611686018427387905:False:False:other\n\
         18446744073709551617:False:False:other\n",
    );
}

/// The expected output is that of Koka 3.2.9.
#[test]
fn a_mask_of_an_unhandled_effect_runs_the_action() {
    assert_program_prints(
        &[(
            "masks.kk",
            r#"import std/core/delayed
import std/core/unsafe

fun act(n : int) : int
  n * 2

fun main()
  val d = delay(fn() { println("ev"); 5 })
  println("before")
  println(d.force)
  println(d.force)
  val s = delay(fn() { "te" ++ "xt" })
  println(s.force ++ "!")
  val o = once(fn() { 7 })
  println(o() + o())
  val m = memo(9)
  println(m.force)
  println(unsafe-total(fn() mask<div>(fn() act(4))))
  val x = unsafe-total
    val y = mask<div>{ act(5) + 1 }
    y * 2
  println(x)
"#,
        )],
        "before\nev\n5\n5\ntext!\n14\n9\n8\n22\n",
    );
}

/// Multi-effect masks that include a handled effect and `mask behind` are not supported.
#[test]
fn a_mask_of_a_handled_effect_is_an_error() {
    for (body, at) in [
        ("mask<div,ask>(fn() ask())", "7:5"),
        ("mask behind<exn>{ ask() }", "7:5"),
    ] {
        let src = format!(
            "effect ask\n  fun ask() : int\n\nfun main()\n  with fun ask() 1\n  println(\n    {body})\n"
        );
        let error = compile_all(&[("main.kk", &src)]).expect_err("a mask of a handled effect");
        let expected = format!("{at}: unsupported expression `InjectExpr`");
        assert!(error.contains(&expected), "{src}\n{error}");
    }
}

/// Overloaded constructors imported from different modules pick the matching arity and tag.
#[test]
fn overloaded_imported_constructors_resolve_by_arity_and_type() {
    assert_program_prints(
        &[
            (
                "main.kk",
                r#"import wrap
fun main()
  val e = std/core/exn/Exception("oops", ExnError)
  val r = Exception(e)
  match r
    Exception(inner) -> println(inner.message)
"#,
            ),
            (
                "wrap.kk",
                r#"pub type wrap-result
  Exception(error : exception)
"#,
            ),
        ],
        "oops\n",
    );
}

/// Module-qualified + locally-qualified names (`pkg/mod/ns/name`) resolve properly.
#[test]
fn module_and_locally_qualified_name_resolves() {
    assert_program_prints(
        &[
            (
                "main.kk",
                r#"import pkg/inner
fun main()
  println(pkg/inner/ns/greet(21))
"#,
            ),
            (
                "pkg/inner.kk",
                r#"pub fun ns/greet(n : int) : int
  n * 2
"#,
            ),
        ],
        "42\n",
    );
}

/// Multi-constructor types expose accessors for fields shared by all constructors.
#[test]
fn shared_field_accessor_across_constructors() {
    assert_program_prints(
        &[(
            "main.kk",
            r#"type cmd
  Start(revision : int, label : string)
  Stop(revision : int)
fun main()
  val a = Start(7, "go")
  val b = Stop(11)
  println(a.revision + b.revision)
"#,
        )],
        "18\n",
    );
}

/// A function that reaches its call through another function, a list, a field or a reference
/// gives its value. The expected output is that of Koka 3.2.9.
#[test]
fn a_function_value_gives_its_result_wherever_it_is_called() {
    assert_program_prints(
        &[(
            "calls.kk",
            r#"struct holder
  run : () -> int

effect ask
  ctl ask-fn() : (() -> int)

fun pass(g : (() -> int) -> int) : int
  g(fn() 8)

fun twice(f : () -> int, h : (() -> int) -> int) : int
  h(f) + h(fn() f() + 1)

fun use-ask() : ask int
  val f = ask-fn()
  f() + 1

fun handled() : int
  with ctl ask-fn() resume(fn() 8)
  use-ask()

fun stored() : div int
  val r = ref(fn() 1)
  r := (fn() 8)
  val f = !r
  f() + 1

val funs : list<() -> int> = [fn() 1, fn() 2]

fun main()
  println(pass(fn(f) f()))
  println(pass(fn(f) f() + 1))
  println(pass(fn(f) if f() > 7 then 1 else 0))
  println(twice(fn() 3, fn(f) f() * 2))
  println([fn() 1, fn() 2].map(fn(f) f() * 10).sum)
  println(funs.map(fn(f) f()).sum)
  val b = Holder(fn() 8)
  println((b.run)() + 1)
  println(stored())
  println(handled())
"#,
        )],
        "8\n9\n1\n14\n30\n3\n9\n9\n9\n",
    );
}

/// The expected output is that of Koka 3.2.9.
#[test]
fn a_constructor_with_fields_is_a_function_value() {
    assert_program_prints(
        &[(
            "constructors.kk",
            r#"type shape
  Circle(r : int)
  Rect(w : int, h : int)
  Empty
struct wrap<a>(item : a)
fun area(s : shape) : int
  match s
    Circle(r) -> r * r * 3
    Rect(w, h) -> w * h
    Empty -> 0
fun twice(f : (int, int) -> shape, a : int) : shape
  f(a, a + 1)
fun make(c : bool) : (int -> shape)
  if c then Circle else fn(k) Rect(k, 2)
fun main()
  [1,2].map(Just).map(fn(m) m.default(0) + 1).show.println
  [1,2].map(Circle).map(area).show.println
  area(twice(Rect, 3)).println
  area(make(True)(2)).println
  area(make(False)(2)).println
  val f = Rect
  [f(1,2), Empty, Circle(1)].map(area).sum.println
  [1,2,3].zipwith([4,5,6], Rect).map(area).show.println
  [1,2].foldr(Nil, Cons).show.println
  [1,2].zipwith([3,4], Tuple2).map(fn(p) p.fst * p.snd).show.println
  ["a","b"].map(Wrap).map(item).join("-").println
  Just(3).map(Wrap).map(fn(w) w.item).default(0).println
  val gs = [Circle, fn(k) Rect(k, k)]
  gs.map(fn(g) area(g(3))).show.println
"#,
        )],
        "[2,3]\n[3,12]\n12\n12\n4\n5\n[4,10,18]\n[1,2]\n[3,8]\na-b\n3\n[27,9]\n",
    );
}

#[test]
fn list_argument_disambiguates_overloaded_calls_from_parameter_type() {
    assert_program_prints(
        &[(
            "list_arg_overload.kk",
            r#"type attr
  Attr(name : string, value : string)

fun id(value : string) : attr
  Attr("id", value)

fun render(label : string, attrs : list<attr> = []) : string
  val body = attrs.map(fn(Attr(k, v)) k ++ "=" ++ v).join(",")
  label ++ ":" ++ body

fun main()
  println(render("loading", attrs=[id("state")]))
  println(render("ready", [id("ok")]))
"#,
        )],
        "loading:id=state\nready:id=ok\n",
    );
}

#[test]
fn unsafe_ptr_eq_compares_ref_identity() {
    assert_program_prints(
        &[(
            "ptr_eq.kk",
            r#"import std/core/unsafe

fun main()
  val a = ref(1)
  val b = ref(1)
  println(unsafe-ptr-eq(a, a))
  println(unsafe-ptr-eq(a, b))
"#,
        )],
        "True\nFalse\n",
    );
}

#[test]
fn identity_inline_extern_returns_argument() {
    assert_program_prints(
        &[(
            "id_extern.kk",
            r##"extern box-val(x : a) : any
  inline "#1"

extern unbox-val(x : any) : a
  inline "#1"

fun main()
  val v : int = unbox-val(box-val(42))
  println(v)
"##,
        )],
        "42\n",
    );
}

#[test]
fn dot_call_distinguishes_same_named_types_across_modules() {
    assert_program_prints(
        &[
            (
                "main.kk",
                r#"import inner

abstract type wrap
  Public-wrap(v : inner/wrap)

fun unwrap(w : wrap) : inner/wrap
  match w
    Public-wrap(x) -> x

pub fun wrap/value(w : wrap) : int
  w.unwrap.value + 1

fun main()
  val w = Public-wrap(inner/make(41))
  println(w.value)
"#,
            ),
            (
                "inner.kk",
                r#"module inner

abstract type wrap
  Inner-wrap(n : int)

pub fun make(n : int) : wrap
  Inner-wrap(n)

pub fun wrap/value(w : wrap) : int
  match w
    Inner-wrap(n) -> n
"#,
            ),
        ],
        "42\n",
    );
}

#[test]
fn fun_effect_op_exception_runs_inner_finally() {
    assert_program_prints(
        &[(
            "fun_op_finally.kk",
            r#"effect ask
  fun boom() : int

fun main()
  val r = mask<exn>
    error/try fn()
      with fun boom()
        throw("kaboom")
      finally(fn() println("fin"), fn()
        boom()
      )
  match r
    Ok(v) -> println("Ok=" ++ v.show)
    Error(e) -> println("Err=" ++ e.message)
"#,
        )],
        "fin\nErr=kaboom\n",
    );
}

#[test]
fn effect_op_overloads_with_same_named_helper_function() {
    assert_program_prints(
        &[(
            "eff_overload.kk",
            r#"effect cancel-eff
  ctl cancel(code : int) : int

pub fun noscope/cancel() : cancel-eff int
  cancel(42)

fun main()
  with ctl cancel(code)
    resume(code + 1)
  println(cancel())
  println(cancel(10))
"#,
        )],
        "43\n11\n",
    );
}

#[test]
fn extend_type_shares_identity_with_imported_open_type() {
    assert_program_prints(
        &[(
            "ext_type.kk",
            r#"pub extend type exception-info
  CustomInfo

fun info-of(e : exception) : exception-info
  e.info

fun main()
  val r = error/try fn()
    throw("boom", CustomInfo)
  match r
    Ok(_) -> println("ok")
    Error(e) -> match info-of(e)
      CustomInfo -> println("custom:" ++ e.message)
      _ -> println("other")
"#,
        )],
        "custom:boom\n",
    );
}

#[test]
fn returned_lambda_inherits_expanded_return_alias_params() {
    assert_program_prints(
        &[(
            "ret_alias_lam.kk",
            r#"pub type box<a>
  con Box(value : a)

pub alias transform<a,b> = box<a> -> box<b>
pub alias str-transform<b> = transform<string, b>

pub fun map(b : box<a>, f : a -> b) : box<b>
  match b
    Box(x) -> Box(f(x))

fun shout() : str-transform<string>
  fn(src)
    src.map(fn(s) s ++ "!")

fun main()
  val f = shout()
  match f(Box("hi"))
    Box(s) -> println(s)
"#,
        )],
        "hi!\n",
    );
}

#[test]
fn overloaded_zero_arg_call_disambiguated_by_dot_receiver() {
    assert_program_prints(
        &[(
            "dot_recv_overload.kk",
            r#"pub type bag<a>
  con Bag(items : list<a>)

pub fun empty() : bag<a>
  Bag([])

pub fun count-bag(b : bag<a>) : int
  match b
    Bag(xs) -> xs.length

fun main()
  // `empty()` collides with `std/core/vector/empty` and `std/core/types/cctx/empty`.
  println(empty().count-bag())
  println(count-bag(empty()))
  val b = (empty() : bag<int>)
  println(b.count-bag())
"#,
        )],
        "0\n0\n0\n",
    );
}
