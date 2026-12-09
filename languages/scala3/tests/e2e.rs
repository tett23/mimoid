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
