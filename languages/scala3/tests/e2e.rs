use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_scala3::lower::compile_source;
use std::path::Path;

const SCALA_OFFICIAL: &str = r#"import scala.annotation.tailrec

object ScalaOfficial:
  def tak(x: Int, y: Int, z: Int): Int =
    if y >= x then z
    else tak(tak(x - 1, y, z), tak(y - 1, z, x), tak(z - 1, x, y))

  def queensCount(n: Int): Int =
    def isSafe(col: Int, delta: Int, placed: List[Int]): Boolean = placed match
      case Nil => true
      case q :: rest => q != col && scala.math.abs(q - col) != delta && isSafe(col, delta + 1, rest)
    def search(row: Int, placed: List[Int]): Int =
      if row == n then 1
      else
        var c = 0
        var total = 0
        while c < n do
          if isSafe(c, 1, placed) then total += search(row + 1, c :: placed)
          c += 1
        total
    search(0, Nil)

  def sieveSum(limit: Int): Int =
    val arr = new Array[Int](limit + 1)
    var i = 0
    while i <= limit do
      arr(i) = 1
      i += 1
    var p = 2
    while p * p <= limit do
      if arr(p) == 1 then
        var k = p * p
        while k <= limit do
          arr(k) = 0
          k += p
      p += 1
    var sum = 0
    var q = 2
    while q <= limit do
      if arr(q) == 1 then sum += q
      q += 1
    sum

  @tailrec
  def newtonSqrt(x: Double, g: Double, k: Int): Int =
    if k == 0 then scala.math.round(g).toInt
    else newtonSqrt(x, 0.5 * (g + x / g), k - 1)

  def tryTest(x: Int): Int =
    try
      if x < 0 then throw new RuntimeException("neg")
      x * 2
    catch
      case _: Throwable => 77

  def main(args: Array[String]): Unit =
    val t = tak(18, 12, 6)
    val q = queensCount(8)
    val s = sieveSum(113)
    val sq = newtonSqrt(2000000000000.0, 2000000000000.0, 25)
    val ex = tryTest(-5)
    println(t + q + s + sq + ex)
"#;

const SCALA_LIB: &str = r#"enum Color:
  case R
  case B

enum RBTree:
  case Leaf
  case Node(col: Color, l: RBTree, key: Int, value: Int, r: RBTree)

object ScalaLib:
  def makeBlack(t: RBTree): RBTree = t match
    case RBTree.Leaf => RBTree.Leaf
    case RBTree.Node(_, l, k, v, r) => RBTree.Node(Color.B, l, k, v, r)

  def balance(col: Color, l: RBTree, k: Int, v: Int, r: RBTree): RBTree = (col, l, r) match
    case (Color.B, RBTree.Node(Color.R, RBTree.Node(Color.R, a, xk, xv, b), yk, yv, c), d) =>
      RBTree.Node(Color.R, RBTree.Node(Color.B, a, xk, xv, b), yk, yv, RBTree.Node(Color.B, c, k, v, d))
    case (Color.B, RBTree.Node(Color.R, a, xk, xv, RBTree.Node(Color.R, b, yk, yv, c)), d) =>
      RBTree.Node(Color.R, RBTree.Node(Color.B, a, xk, xv, b), yk, yv, RBTree.Node(Color.B, c, k, v, d))
    case (Color.B, a, RBTree.Node(Color.R, RBTree.Node(Color.R, b, yk, yv, c), zk, zv, d)) =>
      RBTree.Node(Color.R, RBTree.Node(Color.B, a, k, v, b), yk, yv, RBTree.Node(Color.B, c, zk, zv, d))
    case (Color.B, a, RBTree.Node(Color.R, b, yk, yv, RBTree.Node(Color.R, c, zk, zv, d))) =>
      RBTree.Node(Color.R, RBTree.Node(Color.B, a, k, v, b), yk, yv, RBTree.Node(Color.B, c, zk, zv, d))
    case _ => RBTree.Node(col, l, k, v, r)

  def ins(k: Int, v: Int, t: RBTree): RBTree = t match
    case RBTree.Leaf => RBTree.Node(Color.R, RBTree.Leaf, k, v, RBTree.Leaf)
    case RBTree.Node(c, l, tk, tv, r) =>
      if k < tk then balance(c, ins(k, v, l), tk, tv, r)
      else if k > tk then balance(c, l, tk, tv, ins(k, v, r))
      else RBTree.Node(c, l, k, v, r)

  def insert(k: Int, v: Int, t: RBTree): RBTree = makeBlack(ins(k, v, t))

  def lookup(k: Int, t: RBTree): Int = t match
    case RBTree.Leaf => 0
    case RBTree.Node(_, l, tk, tv, r) =>
      if k < tk then lookup(k, l)
      else if k > tk then lookup(k, r)
      else tv

  def stepState(k: Int, st: Int): (Int, Int) = (st * 2 + k, st + k)

  def runContainersState(n: Int): Int =
    var tree: RBTree = RBTree.Leaf
    var curState = 0
    var i = 1
    while i <= n do
      val p = stepState(i, curState)
      curState = p._2
      tree = insert(i, p._1, tree)
      i += 1
    var acc = curState
    var k = 1
    while k <= n do
      acc += lookup(k, tree)
      k += 2
    acc
"#;

const SCALA_PARSER: &str = r#"case class PRes(value: Int, pos: Int)

object ScalaParser:
  def skipWs(s: String, p: Int): Int =
    var i = p
    val n = s.length
    while i < n && s.charAt(i) == ' ' do i += 1
    i

  def parseNat(s: String, p: Int): Option[PRes] =
    val p0 = skipWs(s, p)
    val n = s.length
    if p0 >= n then None
    else
      val c0 = s.charAt(p0)
      if c0 < '0' || c0 > '9' then None
      else
        var acc = 0
        var i = p0
        while i < n && s.charAt(i) >= '0' && s.charAt(i) <= '9' do
          acc = acc * 10 + (s.charAt(i) - '0')
          i += 1
        Some(PRes(acc, i))

  def parseFactor(s: String, p: Int): Option[PRes] =
    val p0 = skipWs(s, p)
    val n = s.length
    if p0 < n && s.charAt(p0) == '(' then
      parseExpr(s, p0 + 1) match
        case None => None
        case Some(r) =>
          val p1 = skipWs(s, r.pos)
          if p1 < n && s.charAt(p1) == ')' then Some(PRes(r.value, p1 + 1))
          else None
    else parseNat(s, p0)

  def parseTerm(s: String, p: Int): Option[PRes] =
    parseFactor(s, p) match
      case None => None
      case Some(r0) =>
        var acc = r0.value
        var pos = skipWs(s, r0.pos)
        var running = true
        while running do
          val n = s.length
          if pos < n && (s.charAt(pos) == '*' || s.charAt(pos) == '/') then
            val op = s.charAt(pos)
            parseFactor(s, pos + 1) match
              case None => running = false
              case Some(r1) =>
                acc = if op == '*' then acc * r1.value else acc / r1.value
                pos = skipWs(s, r1.pos)
          else running = false
        Some(PRes(acc, pos))

  def parseExpr(s: String, p: Int): Option[PRes] =
    parseTerm(s, p) match
      case None => None
      case Some(r0) =>
        var acc = r0.value
        var pos = skipWs(s, r0.pos)
        var running = true
        while running do
          val n = s.length
          if pos < n && (s.charAt(pos) == '+' || s.charAt(pos) == '-') then
            val op = s.charAt(pos)
            parseTerm(s, pos + 1) match
              case None => running = false
              case Some(r1) =>
                acc = if op == '+' then acc + r1.value else acc - r1.value
                pos = skipWs(s, r1.pos)
          else running = false
        Some(PRes(acc, pos))

  def evalExprStr(s: String): Int =
    parseExpr(s, 0) match
      case Some(r) => r.value
      case None => -999999
"#;

const SCALA_MAIN: &str = r#"object ScalaMain:
  def main(args: Array[String]): Unit =
    val a = ScalaLib.runContainersState(15)
    val b = ScalaParser.evalExprStr("((12 + 8) * 3 - 6 / 2) + 42")
    println(a * 1000 + b)
"#;

#[test]
fn scala3_rejects_invalid_syntax() {
    let err = compile_source(Path::new("bad.scala"), "object Bad: def = =", true)
        .expect_err("must reject invalid scala3 syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn scala3_official_e2e() {
    let m = compile_source(Path::new("ScalaOfficial.scala"), SCALA_OFFICIAL, true)
        .expect("compile ScalaOfficial");
    assert_e2e_wasm_and_native(&[m], "1415983\n");
}

#[test]
fn scala3_multi_module_e2e() {
    let main_m =
        compile_source(Path::new("ScalaMain.scala"), SCALA_MAIN, true).expect("compile ScalaMain");
    let lib_m =
        compile_source(Path::new("ScalaLib.scala"), SCALA_LIB, false).expect("compile ScalaLib");
    let parser_m = compile_source(Path::new("ScalaParser.scala"), SCALA_PARSER, false)
        .expect("compile ScalaParser");
    assert_e2e_wasm_and_native(&[main_m, lib_m, parser_m], "800099\n");
}

#[test]
fn adr0024_i3_scala3_higher_order_strings_binary_e2e() {
    let src = r#"object ScExt:
  def church(n: Int): Int =
    val c = (f: Int => Int) => (x: Int) => if n == 0 then x else f(x + n)
    c((y: Int) => y * 2)(3)
  def applyTwice(f: Int => Int, x: Int): Int = f(f(x))
  def bits(): Int = 0b1010 + 0b0101
  def main(args: Array[String]): Unit =
    val v = applyTwice((z: Int) => z + 3, 20)
    println(church(4).toString + " " + bits().toString + " " + v.toString)
"#;
    let m = compile_source(Path::new("ScExt.scala"), src, true).expect("compile ScExt");
    assert_e2e_wasm_and_native(&[m], "14 15 26\n");
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_assert_unsupported(src: &str, line: usize, col: usize, kind: &str) {
    let err = compile_source(Path::new("Adr0051.scala"), src, true)
        .expect_err("must report an unsupported declaration");
    let want = format!("{line}:{col}: unsupported declaration `{kind}`");
    assert!(err.contains(&want), "want `{want}`, got: {err}");
}

fn adr0051_fn_names(src: &str, is_entry: bool) -> Vec<String> {
    let m = compile_source(Path::new("Adr0051.scala"), src, is_entry).expect("compile");
    m.funcs.iter().map(|f| f.name.clone()).collect()
}

fn adr0051_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0051_scala3_{}_{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

const ADR0051_A2_SRC: &str = "class C:\n  def f(x: Int): Int = x + 1\n\nobject Main:\n  def main(args: Array[String]): Unit = println(1)\n";

#[test]
fn adr0051_i1_class_body_def_is_reported() {
    adr0051_assert_unsupported(ADR0051_A2_SRC, 1, 7, "ClassDef");
}

#[test]
fn adr0051_i1_trait_body_def_is_reported() {
    adr0051_assert_unsupported("trait T:\n  def f(x: Int): Int = x + 1\n", 1, 7, "ClassDef");
}

#[test]
fn adr0051_i1_top_val_is_reported() {
    adr0051_assert_unsupported("val x = 1\n", 1, 5, "PatDef");
}

#[test]
fn adr0051_i1_top_var_is_reported() {
    adr0051_assert_unsupported("var x = 1\n", 1, 5, "PatDef");
}

#[test]
fn adr0051_i1_given_is_reported() {
    adr0051_assert_unsupported(
        "given intOrd: Ord[Int] with\n  def compare(a: Int, b: Int): Int = a - b\n",
        1,
        6,
        "GivenDef",
    );
}

#[test]
fn adr0051_i1_extension_is_reported() {
    adr0051_assert_unsupported(
        "extension (x: Int)\n  def twice: Int = x * 2\n",
        1,
        1,
        "Extension",
    );
}

#[test]
fn adr0051_i1_package_body_is_reported() {
    adr0051_assert_unsupported("package p:\n  def f(x: Int): Int = x\n", 1, 1, "Packaging");
}

#[test]
fn adr0051_i1_object_in_object_is_reported() {
    adr0051_assert_unsupported(
        "object O:\n  object I:\n    def f(x: Int): Int = x\n",
        2,
        10,
        "ObjectDef",
    );
}

#[test]
fn adr0051_i1_object_body_expr_is_reported() {
    adr0051_assert_unsupported("object O:\n  println(1)\n", 2, 3, "Expr");
}

#[test]
fn adr0051_i1_object_body_val_is_reported() {
    adr0051_assert_unsupported(
        "object O:\n  val y = 1\n  def f(x: Int): Int = x\n",
        2,
        7,
        "PatDef",
    );
}

#[test]
fn adr0051_i1_enum_body_def_is_reported() {
    adr0051_assert_unsupported(
        "enum E:\n  case A, B\n  def f(x: Int): Int = x\n",
        1,
        6,
        "EnumDef",
    );
}

#[test]
fn adr0051_i1_unsupported_after_lowered_is_reported() {
    adr0051_assert_unsupported(
        "object O:\n  def f(x: Int): Int = x\n\nclass C:\n  def g(x: Int): Int = x\n",
        4,
        7,
        "ClassDef",
    );
}

#[test]
fn adr0051_i2_empty_source_is_unchanged() {
    assert_eq!(adr0051_fn_names("", true), Vec::<String>::new());
    assert_eq!(adr0051_fn_names("", false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_no_code_only_source_is_unchanged() {
    let src = "package p\n\nimport scala.annotation.tailrec\n\ntype Num = Int\n\ncase class P(x: Int, y: Int)\n\nenum Color:\n  case R, G\n\ntrait Marker\n";
    assert_eq!(adr0051_fn_names(src, false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_bodiless_case_class_is_ok() {
    assert_eq!(
        adr0051_fn_names("case class P(x: Int, y: Int)\n", false),
        Vec::<String>::new()
    );
}

#[test]
fn adr0051_i2_existing_e2e_sources_are_unchanged() {
    // Recorded before ADR 0051 was implemented.
    let cases: [(&str, bool, &[&str]); 4] = [
        (
            SCALA_OFFICIAL,
            true,
            &[
                "ScalaOfficial__tak",
                "ScalaOfficial__isSafe_4",
                "ScalaOfficial__search_16",
                "ScalaOfficial__queensCount",
                "ScalaOfficial__sieveSum",
                "ScalaOfficial__newtonSqrt",
                "ScalaOfficial__tryTest",
                "ScalaOfficial__main",
                "ScalaOfficial__main_entry0",
                "mimoid_entry",
            ],
        ),
        (
            SCALA_LIB,
            false,
            &[
                "ScalaLib__makeBlack",
                "ScalaLib__balance",
                "ScalaLib__ins",
                "ScalaLib__insert",
                "ScalaLib__lookup",
                "ScalaLib__stepState",
                "ScalaLib__runContainersState",
            ],
        ),
        (
            SCALA_PARSER,
            false,
            &[
                "ScalaParser__skipWs",
                "ScalaParser__parseNat",
                "ScalaParser__parseFactor",
                "ScalaParser__parseTerm",
                "ScalaParser__parseExpr",
                "ScalaParser__evalExprStr",
            ],
        ),
        (
            SCALA_MAIN,
            true,
            &["ScalaMain__main", "ScalaMain__main_entry0", "mimoid_entry"],
        ),
    ];
    for (src, is_entry, want) in cases {
        assert_eq!(adr0051_fn_names(src, is_entry), want);
    }
}

#[test]
fn adr0051_i3_first_of_two_unsupported_is_reported() {
    adr0051_assert_unsupported(
        "val a = 1\n\nclass C:\n  def f(x: Int): Int = x\n",
        1,
        5,
        "PatDef",
    );
    adr0051_assert_unsupported(
        "class C:\n  def f(x: Int): Int = x\n\nval a = 1\n",
        1,
        7,
        "ClassDef",
    );
}

#[test]
fn adr0051_i4_dump_cst_exits_zero_on_unsupported() {
    let dir = adr0051_tmp_dir("i4");
    let src = dir.join("C.scala");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-scala3"))
        .arg(&src)
        .arg("--dump-cst")
        .output()
        .expect("run mimoid-scala3");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("=== CST") && stdout.contains("ClassDef"),
        "stdout: {stdout}"
    );
}

#[test]
fn adr0051_i5_cli_exits_one_without_output() {
    let dir = adr0051_tmp_dir("i5");
    let src = dir.join("C.scala");
    let obj = dir.join("c.o");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-scala3"))
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .args(["--emit", "obj"])
        .output()
        .expect("run mimoid-scala3");
    assert_eq!(out.status.code(), Some(1));
    assert!(!obj.exists(), "output file must not be created");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let want = format!(
        "scala3: {}:1:7: unsupported declaration `ClassDef`",
        src.display()
    );
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}
