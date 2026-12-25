use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::names::NameEnv;
use mimoid_scala3::lower::{FRONTEND, collect_interface, compile_source, parse};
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
    let err = compile_all(&[("bad.scala", "object Bad: def = =")])
        .expect_err("must reject invalid scala3 syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn scala3_official_e2e() {
    assert_program_prints(&[("ScalaOfficial.scala", SCALA_OFFICIAL)], "1415983\n");
}

#[test]
fn scala3_multi_module_e2e() {
    assert_program_prints(
        &[
            ("ScalaMain.scala", SCALA_MAIN),
            ("ScalaLib.scala", SCALA_LIB),
            ("ScalaParser.scala", SCALA_PARSER),
        ],
        "800099\n",
    );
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
    assert_program_prints(&[("ScExt.scala", src)], "14 15 26\n");
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_assert_unsupported(src: &str, line: usize, col: usize, kind: &str) {
    let err = compile_one("Adr0051.scala", src, true)
        .expect_err("must report an unsupported declaration");
    let want = format!("{line}:{col}: unsupported declaration `{kind}`");
    assert!(err.contains(&want), "want `{want}`, got: {err}");
}

fn adr0051_fn_names(src: &str, is_entry: bool) -> Vec<String> {
    adr0051_fn_names_with(src, &[], is_entry)
}

/// The functions of `src` compiled with `deps`, the files it uses.
fn adr0051_fn_names_with(src: &str, deps: &[(&str, &str)], is_entry: bool) -> Vec<String> {
    let mods = if is_entry {
        let mut inputs = vec![("Adr0051.scala", src)];
        inputs.extend_from_slice(deps);
        compile_all(&inputs).expect("compile")
    } else {
        vec![compile_one("Adr0051.scala", src, false).expect("compile")]
    };
    mods[0].funcs.iter().map(|f| f.name.clone()).collect()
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

const ADR0051_A2_SRC: &str =
    "object O:\n  println(1)\n\nobject Main:\n  def main(args: Array[String]): Unit = println(1)\n";

#[test]
fn adr0051_i1_class_body_def_is_lowered() {
    assert!(
        compile_one(
            "Adr0051.scala",
            "class C:\n  def f(x: Int): Int = x + 1\n",
            false
        )
        .is_ok()
    );
}

#[test]
fn adr0051_i1_trait_body_def_is_lowered() {
    assert!(
        compile_one(
            "Adr0051.scala",
            "trait T:\n  def f(x: Int): Int = x + 1\n",
            false
        )
        .is_ok()
    );
}

#[test]
fn adr0051_i1_top_val_is_lowered() {
    assert!(compile_one("Adr0051.scala", "val x = 1\n", false).is_ok());
}

#[test]
fn adr0051_i1_top_var_is_lowered() {
    assert!(compile_one("Adr0051.scala", "var x = 1\n", false).is_ok());
}

#[test]
fn adr0051_i1_given_is_lowered() {
    assert!(
        compile_one(
            "Adr0051.scala",
            "trait Ord[A]\ngiven intOrd: Ord[Int] with\n  def compare(a: Int, b: Int): Int = a - b\n",
            false
        )
        .is_ok()
    );
}

#[test]
fn adr0051_i1_extension_is_lowered() {
    assert!(
        compile_one(
            "Adr0051.scala",
            "extension (x: Int)\n  def twice: Int = x * 2\n",
            false
        )
        .is_ok()
    );
}

#[test]
fn adr0051_i1_package_body_patdef_is_lowered() {
    assert!(compile_one("Adr0051.scala", "package p:\n  val x = 1\n", false).is_ok());
}

#[test]
fn adr0051_i1_object_in_object_patdef_is_lowered() {
    assert!(
        compile_one(
            "Adr0051.scala",
            "object O:\n  object I:\n    val y = 1\n",
            false
        )
        .is_ok()
    );
}

#[test]
fn adr0051_i1_object_body_expr_is_reported() {
    adr0051_assert_unsupported("object O:\n  println(1)\n", 2, 3, "Expr");
}

#[test]
fn adr0051_i1_object_body_val_is_lowered() {
    assert!(
        compile_one(
            "Adr0051.scala",
            "object O:\n  val y = 1\n  def f(x: Int): Int = x\n",
            false
        )
        .is_ok()
    );
}

#[test]
fn adr0051_i1_enum_body_def_is_lowered() {
    assert!(
        compile_one(
            "Adr0051.scala",
            "enum E:\n  case A, B\n  def f(x: Int): Int = x\n",
            false
        )
        .is_ok()
    );
}

#[test]
fn adr0051_i1_unsupported_after_lowered_is_reported() {
    adr0051_assert_unsupported(
        "object O:\n  def f(x: Int): Int = x\n\nobject P:\n  println(1)\n",
        5,
        3,
        "Expr",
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
    // Recorded before ADR 0051 was implemented. ADR 0052 qualifies the names the lowering
    // generates with the module path and the input index (`ScalaOfficial__1f0_`); the
    // functions and their order are unchanged. The entry sources are compiled with the files
    // they use.
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], bool, &'a [&'a str]);
    let cases: [Case; 4] = [
        (
            SCALA_OFFICIAL,
            &[],
            true,
            &[
                "ScalaOfficial__tak",
                "ScalaOfficial__1f0__text_9",
                "ScalaOfficial__1f0__lam_22",
                "ScalaOfficial__1f0_isSafe_4",
                "ScalaOfficial__1f0_search_30",
                "ScalaOfficial__queensCount",
                "ScalaOfficial__sieveSum",
                "ScalaOfficial__newtonSqrt",
                "ScalaOfficial__tryTest",
                "ScalaOfficial__main",
                "ScalaOfficial__1f0_main_entry0",
                "mimoid_entry",
            ],
        ),
        (
            SCALA_LIB,
            &[],
            false,
            &[
                "ScalaLib__1f0__lam_4",
                "ScalaLib__makeBlack",
                "ScalaLib__1f0__lam_24",
                "ScalaLib__balance",
                "ScalaLib__1f0__lam_119",
                "ScalaLib__ins",
                "ScalaLib__insert",
                "ScalaLib__1f0__lam_146",
                "ScalaLib__lookup",
                "ScalaLib__stepState",
                "ScalaLib__runContainersState",
            ],
        ),
        (
            SCALA_PARSER,
            &[],
            false,
            &[
                "ScalaParser__skipWs",
                "ScalaParser__parseNat",
                "ScalaParser__1f0__lam_60",
                "ScalaParser__parseFactor",
                "ScalaParser__1f0__lam_93",
                "ScalaParser__1f0__lam_132",
                "ScalaParser__parseTerm",
                "ScalaParser__1f0__lam_171",
                "ScalaParser__1f0__lam_210",
                "ScalaParser__parseExpr",
                "ScalaParser__1f0__lam_248",
                "ScalaParser__evalExprStr",
            ],
        ),
        (
            SCALA_MAIN,
            &[
                ("ScalaLib.scala", SCALA_LIB),
                ("ScalaParser.scala", SCALA_PARSER),
            ],
            true,
            &[
                "ScalaMain__main",
                "ScalaMain__1f0_main_entry0",
                "mimoid_entry",
            ],
        ),
    ];
    // Without an inference the operations are code that stops, which only the numbers show.
    for (src, deps, is_entry, want) in cases {
        let mut names = adr0051_fn_names_with(src, deps, is_entry);
        // `new Array` uses an exception of the standard library (ADR 0258).
        names.retain(|name| !name.starts_with("scala__"));
        assert_eq!(names, want);
    }
}

#[test]
fn adr0051_i3_first_of_two_unsupported_is_reported() {
    adr0051_assert_unsupported("object O:\n  println(1)\n  println(2)\n", 2, 3, "Expr");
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
        stdout.contains("=== CST") && stdout.contains("ObjectDef"),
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
        "scala3: {}:2:3: unsupported declaration `Expr`",
        src.display()
    );
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

// ADR 0052: module-qualified symbols and `import` resolution.

const ADR0052_UTIL: &str = "object Util:\n  def f(x: Int): Int = x + 1\n";

/// An entry `object Main` whose `main` runs `body` (line 3, starting at column 5).
fn adr0052_main(body: &str) -> String {
    format!("object Main:\n  def main(args: Array[String]): Unit =\n    {body}\n")
}

/// Like [`adr0052_main`], with `prelude` (imports, a package clause) before the object.
fn adr0052_main_with(prelude: &str, body: &str) -> String {
    format!("{prelude}{}", adr0052_main(body))
}

fn adr0052_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0052_scala3_{}_{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn adr0052_assert_error(inputs: &[(&str, &str)], want: &str) {
    let err = compile_all(inputs).expect_err("must be rejected");
    assert!(err.contains(want), "want `{want}`, got: {err}");
}

const ADR0052_PKG_A: &str =
    "package a\n\nobject Util:\n  def f(x: Int): Int =\n    val g = (y: Int) => y + 1\n    g(x)\n";
const ADR0052_PKG_B: &str =
    "package b\n\nobject Util:\n  def f(x: Int): Int =\n    val g = (y: Int) => y * 2\n    g(x)\n";

#[test]
fn adr0052_i1_same_named_objects_in_two_packages_and_lambdas_link() {
    let main = adr0052_main("println(a.Util.f(1).toString + \" \" + b.Util.f(10).toString)");
    assert_program_prints(
        &[
            ("Main.scala", &main),
            ("A.scala", ADR0052_PKG_A),
            ("B.scala", ADR0052_PKG_B),
        ],
        "2 20\n",
    );
}

#[test]
fn adr0052_i1_generated_names_are_qualified_by_module_and_input_index() {
    let main = adr0052_main("println(a.Util.f(1) + p.q.twice(2))");
    let mods = compile_all(&[
        ("Main.scala", &main),
        ("A.scala", ADR0052_PKG_A),
        ("B.scala", ADR0052_PKG_B),
        ("Q.scala", "package p.q\n\ndef twice(x: Int): Int = x * 2\n"),
    ])
    .expect("compile");
    let names: Vec<&str> = mods
        .iter()
        .flat_map(|m| m.funcs.iter())
        .map(|f| f.name.as_str())
        .collect();
    for want in [
        "Main__main",
        "Main__1f0_main_entry0",
        "a__Util__f",
        "b__Util__f",
        "p__q__twice",
    ] {
        assert!(names.contains(&want), "{want} not in {names:?}");
    }
    assert!(
        names.iter().any(|n| n.starts_with("a__Util__1f1__lam_")),
        "{names:?}"
    );
    assert!(
        names.iter().any(|n| n.starts_with("b__Util__1f2__lam_")),
        "{names:?}"
    );
}

const ADR0052_CTOR_A: &str = "object A:\n  case class T(x: Int)\n  def get(v: T): Int = v match\n    case T(x) => x\n  def make(x: Int): T = T(x)\n";
const ADR0052_CTOR_B: &str = "object B:\n  case class T(x: Int, y: Int)\n  def get(v: T): Int = v match\n    case T(x, y) => x + y\n  def make(x: Int, y: Int): T = T(x, y)\n";

#[test]
fn adr0052_i2_same_named_case_classes_with_different_arity_are_distinguished() {
    let main = "object Main:\n  def main(args: Array[String]): Unit =\n    val s = A.get(A.make(1)) + B.get(B.make(2, 3))\n    val t = A.T(5) match\n      case A.T(x) => x\n    val u = B.T(1, 2) match\n      case B.T(x, y) => x * 10 + y\n    println(s.toString + \" \" + t.toString + \" \" + u.toString)\n";
    assert_program_prints(
        &[
            ("Main.scala", main),
            ("A.scala", ADR0052_CTOR_A),
            ("B.scala", ADR0052_CTOR_B),
        ],
        "6 5 12\n",
    );
}

#[test]
fn adr0052_i2_constructor_tags_are_qualified_and_builtins_fixed() {
    let main = adr0052_main("println(A.get(A.make(1)))");
    let mods = compile_all(&[
        ("Main.scala", &main),
        ("A.scala", ADR0052_CTOR_A),
        ("B.scala", ADR0052_CTOR_B),
        (
            "E.scala",
            "package e\n\nenum Color:\n  case R, G\n\ncase class T(x: Int)\n",
        ),
    ])
    .expect("compile");
    let ctor = |m: &FrontendCoreModule, name: &str| {
        m.ctors
            .iter()
            .find(|c| c.name == name)
            .map(|c| (c.tag, c.arity))
    };
    let a = ctor(&mods[1], "A__T").expect("A__T");
    let b = ctor(&mods[2], "B__T").expect("B__T");
    let e = ctor(&mods[3], "e__T").expect("e__T");
    assert!(ctor(&mods[3], "e__Color__R").is_some());
    assert_eq!(a.1, 1);
    assert_eq!(b.1, 2);
    assert_ne!(a.0, b.0);
    assert_ne!(a.0, e.0);
    for m in &mods {
        assert!(ctor(m, "T").is_none());
        assert_eq!(ctor(m, "None"), Some((102, 0)));
        assert_eq!(ctor(m, "Some"), Some((103, 1)));
        assert_eq!(ctor(m, "_Cons"), Some((101, 2)));
    }
}

#[test]
fn adr0052_i3_unresolved_function_reports_line_and_column() {
    adr0052_assert_error(
        &[("Main.scala", &adr0052_main("println(g(1))"))],
        "Main.scala:3:13: unresolved name `g`",
    );
}

#[test]
fn adr0052_i3_reference_to_another_file_alone_is_unresolved() {
    adr0052_assert_error(
        &[("Main.scala", &adr0052_main("println(Util.f(41))"))],
        "Main.scala:3:13: unresolved name `Util.f`",
    );
    adr0052_assert_error(
        &[(
            "Main.scala",
            &adr0052_main_with("import Util.f\n\n", "println(f(41))"),
        )],
        "Main.scala:1:1: unknown module `Util`",
    );
}

#[test]
fn adr0052_i3_unresolved_qualified_name_and_value_are_reported() {
    adr0052_assert_error(
        &[
            ("Main.scala", &adr0052_main("println(Util.g(41))")),
            ("Util.scala", ADR0052_UTIL),
        ],
        "Main.scala:3:13: unresolved name `Util.g`",
    );
    adr0052_assert_error(
        &[("Main.scala", &adr0052_main("println(y)"))],
        "Main.scala:3:13: unresolved name `y`",
    );
    adr0052_assert_error(
        &[("Main.scala", &adr0052_main("println(Nope.Leaf)"))],
        "Main.scala:3:13: unresolved name `Nope.Leaf`",
    );
}

#[test]
fn adr0052_i3_unresolved_constructor_is_reported() {
    adr0052_assert_error(
        &[("Main.scala", &adr0052_main("println(Foo(1))"))],
        "Main.scala:3:13: unresolved name `Foo`",
    );
    adr0052_assert_error(
        &[(
            "Main.scala",
            "object Main:\n  def g(v: Int): Int = v match\n    case Foo(x) => x\n  def main(args: Array[String]): Unit = println(g(1))\n",
        )],
        "Main.scala:3:10: unresolved name `Foo`",
    );
}

#[test]
fn adr0052_i3_unresolved_name_inside_match_arm_is_reported() {
    adr0052_assert_error(
        &[(
            "Main.scala",
            "object Main:\n  def g(v: Int): Int = v match\n    case _ => h(v)\n  def main(args: Array[String]): Unit = println(g(1))\n",
        )],
        "Main.scala:3:15: unresolved name `h`",
    );
}

#[test]
fn adr0052_i3_cli_reports_unresolved_name_with_file() {
    let dir = adr0052_tmp_dir("i3_cli");
    let src = dir.join("Main.scala");
    let exe = dir.join("m");
    std::fs::write(&src, adr0052_main("println(f(41))")).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-scala3"))
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run mimoid-scala3");
    assert_eq!(out.status.code(), Some(1));
    assert!(!exe.exists(), "output file must not be created");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let want = format!("scala3: {}:3:13: unresolved name `f`", src.display());
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

#[test]
fn adr0052_i3_unknown_module_is_reported_and_stdlib_is_skipped() {
    adr0052_assert_error(
        &[(
            "Main.scala",
            &adr0052_main_with("import nope.Thing\n", "println(1)"),
        )],
        "Main.scala:1:1: unknown module `nope`",
    );
    adr0052_assert_error(
        &[(
            "Main.scala",
            &adr0052_main_with("import Nope.*\n", "println(1)"),
        )],
        "Main.scala:1:1: unknown module `Nope`",
    );
    adr0052_assert_error(
        &[(
            "Main.scala",
            "object Main:\n  import Nope.{f, g}\n  def main(args: Array[String]): Unit = println(1)\n",
        )],
        "Main.scala:2:3: unknown module `Nope`",
    );
    assert_program_prints(
        &[(
            "Main.scala",
            &adr0052_main_with(
                "import scala.annotation.tailrec\nimport scala.collection.mutable\nimport java.util.*\nimport javax.swing.JFrame\nimport math.Pi\nimport _root_.scala.StringContext\nimport _root_.java.util.concurrent._\nimport _root_.java.math.{BigDecimal, BigInteger}\n",
                "println(1)",
            ),
        )],
        "1\n",
    );
    adr0052_assert_error(
        &[(
            "Main.scala",
            &adr0052_main_with("import _root_.nope.Thing\n", "println(1)"),
        )],
        "Main.scala:1:1: unknown module `_root_.nope`",
    );
    assert_program_prints(
        &[(
            "Main.scala",
            &adr0052_main_with("import scala.math.max\n", "println(max(1, 2))"),
        )],
        "2\n",
    );
    adr0052_assert_error(
        &[(
            "Main.scala",
            &adr0052_main_with(
                "import java.security.MessageDigest\n",
                "println(MessageDigest.getInstance(\"MD5\"))",
            ),
        )],
        "Main.scala:4:13: unsupported stdlib or jdk symbol `java.security.MessageDigest.getInstance`",
    );
}

fn adr0052_permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    (0..items.len())
        .flat_map(|i| {
            let mut rest = items.to_vec();
            let head = rest.remove(i);
            adr0052_permutations(&rest).into_iter().map(move |mut p| {
                p.insert(0, head.clone());
                p
            })
        })
        .collect()
}

#[test]
fn adr0052_i4_permuting_non_entry_inputs_keeps_the_output() {
    let main = adr0052_main_with("import C.h\n", "println(h(5))");
    let deps = [
        (
            "A.scala",
            "object A:\n  def f(x: Int): Int =\n    val k = (y: Int) => y + 1\n    k(x)\n",
        ),
        (
            "B.scala",
            "object B:\n  import A.f\n  def g(x: Int): Int =\n    val k = (y: Int) => f(y) * 2\n    k(x)\n",
        ),
        (
            "C.scala",
            "import B.*\n\nobject C:\n  def h(x: Int): Int =\n    val k = (y: Int) => g(y) + A.f(0)\n    k(x)\n",
        ),
    ];
    let perms = adr0052_permutations(&deps);
    assert_eq!(perms.len(), 6);
    for perm in perms {
        let mut inputs = vec![("Main.scala", main.as_str())];
        inputs.extend(perm);
        assert_program_prints(&inputs, "13\n");
    }
}

#[test]
fn adr0052_i5_a2_qualified_reference_prints_42() {
    assert_program_prints(
        &[
            ("Main.scala", &adr0052_main("println(Util.f(41))")),
            ("Util.scala", ADR0052_UTIL),
        ],
        "42\n",
    );
}

#[test]
fn adr0052_i5_a2_import_reference_prints_42() {
    assert_program_prints(
        &[
            (
                "Main.scala",
                &adr0052_main_with("import Util.f\n\n", "println(f(41))"),
            ),
            ("Util.scala", ADR0052_UTIL),
        ],
        "42\n",
    );
}

const ADR0052_LIB_UTIL: &str = "package lib\n\nobject Util:\n  def f(x: Int): Int = x + 1\n  def g(x: Int): Int = x + 2\n  def three(): Int = 3\n";

#[test]
fn adr0052_i5_import_forms_resolve() {
    let cases: [(&str, &str); 9] = [
        ("import lib.Util.f\n", "println(f(41))"),
        ("import lib.Util.*\n", "println(f(41) + g(1) - three())"),
        ("import lib.Util.{f, g as h}\n", "println(f(1) + h(38))"),
        ("import lib.Util.{f => k}\n", "println(k(41))"),
        ("import lib.Util\n", "println(Util.f(41))"),
        ("import lib.Util as U\n", "println(U.f(41))"),
        ("import lib.*\n", "println(Util.f(41))"),
        ("import lib.Util.g, lib.Util.f\n", "println(f(g(39)))"),
        ("", "println(lib.Util.f(41))"),
    ];
    for (prelude, body) in cases {
        assert_program_prints(
            &[
                ("Main.scala", &adr0052_main_with(prelude, body)),
                ("Util.scala", ADR0052_LIB_UTIL),
            ],
            "42\n",
        );
    }
}

#[test]
fn adr0052_i5_imports_inside_objects_and_blocks_resolve() {
    let main = "object Main:\n  import lib.Util.f\n  def main(args: Array[String]): Unit =\n    import lib.Util.g\n    println(f(g(39)))\n";
    assert_program_prints(
        &[("Main.scala", main), ("Util.scala", ADR0052_LIB_UTIL)],
        "42\n",
    );
}

#[test]
fn adr0052_i5_same_package_in_other_files_resolves() {
    assert_program_prints(
        &[
            (
                "Main.scala",
                &adr0052_main_with("package p\n\n", "println(Util.f(twice(20)))"),
            ),
            (
                "Util.scala",
                "package p\n\nobject Util:\n  def f(x: Int): Int = x + 2\n",
            ),
            (
                "Twice.scala",
                "package p\n\ndef twice(x: Int): Int = x * 2\n",
            ),
        ],
        "42\n",
    );
}

#[test]
fn adr0052_i5_local_definition_shadows_import() {
    let main = "import Util.f\n\nobject Main:\n  def main(args: Array[String]): Unit =\n    def f(x: Int): Int = x * 100\n    println(f(2))\n";
    assert_program_prints(
        &[("Main.scala", main), ("Util.scala", ADR0052_UTIL)],
        "200\n",
    );
}

#[test]
fn adr0052_i5_same_module_definition_shadows_import() {
    let main = "import Util.f\n\nobject Main:\n  def f(x: Int): Int = x * 10\n  def main(args: Array[String]): Unit =\n    println(f(2))\n";
    assert_program_prints(
        &[("Main.scala", main), ("Util.scala", ADR0052_UTIL)],
        "20\n",
    );
}

#[test]
fn adr0052_i5_import_shadows_same_package_in_other_files() {
    assert_program_prints(
        &[
            (
                "Main.scala",
                &adr0052_main_with("package p\n\nimport lib.Util.f\n\n", "println(f(41))"),
            ),
            ("F.scala", "package p\n\ndef f(x: Int): Int = x * 1000\n"),
            ("Util.scala", ADR0052_LIB_UTIL),
        ],
        "42\n",
    );
}

const ADR0052_A_F: &str = "object A:\n  def f(x: Int): Int = x + 1\n";
const ADR0052_B_F: &str = "object B:\n  def f(x: Int): Int = x + 2\n";

#[test]
fn adr0052_i6_explicit_import_beats_wildcard() {
    for (prelude, want) in [
        ("import A.*\nimport B.f\n", "42\n"),
        ("import B.f\nimport A.*\n", "42\n"),
        ("import B.*\nimport A.f\n", "41\n"),
    ] {
        assert_program_prints(
            &[
                ("Main.scala", &adr0052_main_with(prelude, "println(f(40))")),
                ("A.scala", ADR0052_A_F),
                ("B.scala", ADR0052_B_F),
            ],
            want,
        );
    }
}

#[test]
fn adr0052_i6_two_equally_strong_imports_of_a_used_name_are_an_error() {
    for prelude in ["import A.f\nimport B.f\n", "import A.*\nimport B.*\n"] {
        adr0052_assert_error(
            &[
                ("Main.scala", &adr0052_main_with(prelude, "println(f(40))")),
                ("A.scala", ADR0052_A_F),
                ("B.scala", ADR0052_B_F),
            ],
            "Main.scala:5:13: ambiguous name `f`",
        );
    }
}

#[test]
fn adr0052_i6_two_imports_of_an_unused_name_are_not_an_error() {
    assert_program_prints(
        &[
            (
                "Main.scala",
                &adr0052_main_with("import A.*\nimport B.*\n", "println(A.f(40))"),
            ),
            ("A.scala", ADR0052_A_F),
            ("B.scala", ADR0052_B_F),
        ],
        "41\n",
    );
}

const ADR0052_PRIVATE_UTIL: &str = "object Util:\n  private def g(x: Int): Int = x\n  protected def h(x: Int): Int = x\n  def f(x: Int): Int = g(x) + h(0) + 1\n";

#[test]
fn adr0052_i7_private_member_is_not_visible_from_another_module() {
    adr0052_assert_error(
        &[
            ("Main.scala", &adr0052_main("println(Util.g(1))")),
            ("Util.scala", ADR0052_PRIVATE_UTIL),
        ],
        "Main.scala:3:13: unresolved name `Util.g`",
    );
    adr0052_assert_error(
        &[
            (
                "Main.scala",
                &adr0052_main_with("import Util.*\n", "println(h(1))"),
            ),
            ("Util.scala", ADR0052_PRIVATE_UTIL),
        ],
        "Main.scala:4:13: unresolved name `h`",
    );
}

#[test]
fn adr0052_i7_private_member_is_visible_within_its_module() {
    assert_program_prints(
        &[
            ("Main.scala", &adr0052_main("println(Util.f(41))")),
            ("Util.scala", ADR0052_PRIVATE_UTIL),
        ],
        "42\n",
    );
}

// ADR 0056: nested `object`s and `package a { ... }` blocks.

const ADR0056_UTIL: &str = "object Util:\n  def f(x: Int): Int = x * 1000\n";

fn adr0056_fn_names(mods: &[FrontendCoreModule]) -> Vec<String> {
    mods.iter()
        .flat_map(|m| m.funcs.iter())
        .map(|f| f.name.clone())
        .collect()
}

#[test]
fn adr0056_i1_nested_object_definitions_are_qualified() {
    let nested = "object A:\n  object B:\n    def f(x: Int): Int = x + 1\n";
    let main = adr0052_main("println(A.B.f(41))");
    let inputs = [("Main.scala", main.as_str()), ("A.scala", nested)];
    assert_program_prints(&inputs, "42\n");
    let names = adr0056_fn_names(&compile_all(&inputs).expect("compile"));
    assert!(names.contains(&"A__B__f".to_owned()), "{names:?}");
    // Three levels, braces.
    let deep = "object A {\n  object B {\n    object C {\n      def f(x: Int): Int = x + 2\n    }\n  }\n}\n";
    assert_program_prints(
        &[
            ("Main.scala", &adr0052_main("println(A.B.C.f(40))")),
            ("A.scala", deep),
        ],
        "42\n",
    );
}

#[test]
fn adr0056_i1_packaging_block_definitions_are_qualified() {
    let block = "package a {\n  object C {\n    def f(x: Int): Int = x + 1\n  }\n  def g(x: Int): Int = x * 2\n}\n";
    let main = adr0052_main("println(a.C.f(a.g(20) + 1))");
    let inputs = [("Main.scala", main.as_str()), ("A.scala", block)];
    assert_program_prints(&inputs, "42\n");
    let names = adr0056_fn_names(&compile_all(&inputs).expect("compile"));
    for want in ["a__C__f", "a__g"] {
        assert!(names.contains(&want.to_owned()), "{want} not in {names:?}");
    }
}

#[test]
fn adr0056_i1_nested_packagings_after_a_package_clause_are_qualified() {
    let block = "package p\n\npackage a:\n  package b:\n    object C:\n      def f(x: Int): Int = x + 1\n  object D:\n    def f(x: Int): Int = x + 2\n";
    let main = adr0052_main("println(p.a.b.C.f(p.a.D.f(38) + 1))");
    let inputs = [("Main.scala", main.as_str()), ("P.scala", block)];
    assert_program_prints(&inputs, "42\n");
    let names = adr0056_fn_names(&compile_all(&inputs).expect("compile"));
    for want in ["p__a__b__C__f", "p__a__D__f"] {
        assert!(names.contains(&want.to_owned()), "{want} not in {names:?}");
    }
    // `import` of a packaging block's object.
    assert_program_prints(
        &[
            (
                "Main.scala",
                &adr0052_main_with("import p.a.b.C\n", "println(C.f(41))"),
            ),
            ("P.scala", block),
        ],
        "42\n",
    );
}

#[test]
fn adr0056_i2_inner_definition_shadows_outer() {
    let a = "object A:\n  def f(x: Int): Int = x + 1\n  def k(x: Int): Int = x + 10\n  object B:\n    def f(x: Int): Int = x * 100\n    def g(x: Int): Int = f(x) + k(0)\n  def h(x: Int): Int = f(x)\n";
    assert_program_prints(
        &[
            (
                "Main.scala",
                &adr0052_main("println(A.B.g(2).toString + \" \" + A.h(2).toString)"),
            ),
            ("A.scala", a),
        ],
        "210 3\n",
    );
    // A packaging block's names are seen from the objects inside it, and shadowed by them.
    let p = "package q {\n  def f(x: Int): Int = x + 1\n  def k(x: Int): Int = x + 10\n  object O {\n    def f(x: Int): Int = x * 100\n    def g(x: Int): Int = f(x) + k(0)\n  }\n}\n";
    assert_program_prints(
        &[
            ("Main.scala", &adr0052_main("println(q.O.g(2))")),
            ("Q.scala", p),
        ],
        "210\n",
    );
}

#[test]
fn adr0056_i3_qualified_reference_searches_nested_modules_outward_first() {
    let a = "object A:\n  object B:\n    def f(x: Int): Int = x + 1\n  def g(x: Int): Int = B.f(x)\n  object C:\n    def h(x: Int): Int = B.f(x) + Util.f(0)\n";
    let b = "object B:\n  def f(x: Int): Int = x * 1000\n";
    assert_program_prints(
        &[
            (
                "Main.scala",
                &adr0052_main(
                    "println(A.g(41).toString + \" \" + A.C.h(41).toString + \" \" + B.f(1).toString)",
                ),
            ),
            ("A.scala", a),
            ("B.scala", b),
            ("Util.scala", ADR0056_UTIL),
        ],
        "42 42 1000\n",
    );
}

#[test]
fn adr0056_i3_private_nested_object_is_visible_only_inside_its_enclosing_module() {
    let a = "object A:\n  private object B:\n    def f(x: Int): Int = x + 1\n    private def p(x: Int): Int = x\n  def g(x: Int): Int = B.f(x)\n";
    assert_program_prints(
        &[
            ("Main.scala", &adr0052_main("println(A.g(41))")),
            ("A.scala", a),
        ],
        "42\n",
    );
    adr0052_assert_error(
        &[
            ("Main.scala", &adr0052_main("println(A.B.f(41))")),
            ("A.scala", a),
        ],
        "Main.scala:3:13: unresolved name `A.B.f`",
    );
    let a2 = "object A:\n  object B:\n    private def p(x: Int): Int = x\n  def g(x: Int): Int = B.p(x)\n";
    adr0052_assert_error(
        &[
            ("Main.scala", &adr0052_main("println(A.g(41))")),
            ("A.scala", a2),
        ],
        "A.scala:4:24: unresolved name `B.p`",
    );
}

#[test]
fn adr0056_i4_import_inside_nested_scope_ends_with_it() {
    let a = "object A:\n  object B:\n    import Util.f\n    def g(x: Int): Int = f(x)\n  def h(x: Int): Int = f(x)\n";
    adr0052_assert_error(
        &[
            ("Main.scala", &adr0052_main("println(A.B.g(1))")),
            ("A.scala", a),
            ("Util.scala", ADR0056_UTIL),
        ],
        "A.scala:5:24: unresolved name `f`",
    );
    let ok = "object A:\n  object B:\n    import Util.f\n    def g(x: Int): Int = f(x)\n";
    assert_program_prints(
        &[
            ("Main.scala", &adr0052_main("println(A.B.g(1))")),
            ("A.scala", ok),
            ("Util.scala", ADR0056_UTIL),
        ],
        "1000\n",
    );
    let p =
        "package q {\n  import Util.f\n  def g(x: Int): Int = f(x)\n}\ndef h(x: Int): Int = f(x)\n";
    adr0052_assert_error(
        &[
            ("Main.scala", &adr0052_main("println(q.g(1))")),
            ("Q.scala", p),
            ("Util.scala", ADR0056_UTIL),
        ],
        "Q.scala:5:22: unresolved name `f`",
    );
}

#[test]
fn adr0056_i7_permuting_non_entry_inputs_keeps_the_output() {
    let main = adr0052_main("println(r.C.h(5))");
    let deps = [
        (
            "A.scala",
            "object A:\n  object N:\n    def f(x: Int): Int =\n      val k = (y: Int) => y + 1\n      k(x)\n",
        ),
        (
            "B.scala",
            "package q {\n  object B {\n    object M {\n      import A.N.f\n      def g(x: Int): Int = f(x) * 2\n    }\n  }\n}\n",
        ),
        (
            "C.scala",
            "package r:\n  object C:\n    def h(x: Int): Int =\n      val k = (y: Int) => q.B.M.g(y) + A.N.f(0)\n      k(x)\n",
        ),
    ];
    let perms = adr0052_permutations(&deps);
    assert_eq!(perms.len(), 6);
    for perm in perms {
        let mut inputs = vec![("Main.scala", main.as_str())];
        inputs.extend(perm);
        assert_program_prints(&inputs, "13\n");
    }
}

#[test]
fn adr0053_a2_long_list_and_map() {
    assert_program_prints(
        &[(
            "Main.scala",
            r#"object Main:
  def assocFind[K, V](k: K, xs: List[(K, V)]): Option[V] = xs match
    case Nil => None
    case (k0, v) :: rest => if k == k0 then Some(v) else assocFind(k, rest)

  def main(args: Array[String]): Unit =
    val a: Long = 9223372036854775807L
    val b: Long = (-9223372036854775807L) - 1L
    val c: Long = (1L << 35) + 8L
    val xs = a :: b :: c :: Nil
    val m = ("a", a) :: ("b", b) :: ("c", c) :: Nil
    xs match
      case x0 :: x1 :: x2 :: _ =>
        (assocFind("a", m), assocFind("b", m), assocFind("c", m)) match
          case (Some(va), Some(vb), Some(vc)) =>
            println(x0.toString + " " + x1.toString + " " + x2.toString + " " + va.toString + " " + vb.toString + " " + vc.toString)
          case _ => println("bad")
      case _ => println("bad")
"#,
        )],
        "9223372036854775807 -9223372036854775808 34359738376 9223372036854775807 -9223372036854775808 34359738376\n",
    );
}

#[test]
fn adr0146_i4_unused_raw_field_is_not_dropped_on_reuse() {
    assert_program_prints(
        &[(
            "Main.scala",
            r#"object Main:
  def main(args: Array[String]): Unit =
    val f = (x: Long) => (x % 2L, x / 2L)
    f(4611686018427387904L) match
      case (a, _) =>
        f(2L) match
          case (_, d) =>
            println(a)
            println(d)
"#,
        )],
        "0\n1\n",
    );
}

/// Strings, booleans and characters keep their type through variables, parameters and results.
/// The expected lines are the output of Scala 3.5.0 (ADR 0307).
#[test]
fn values_of_a_known_type_are_joined_compared_and_printed_by_it() {
    assert_program_prints(
        &[(
            "Main.scala",
            r#"object Main:
  val top: String = "top"
  def say(s: String): Unit = println("evaluated " + s)
  def bang(s: String): String = s + "!"
  def same(a: String, b: String): Unit = println(a == b)
  def differ(a: String, b: String): Unit = println(a != b)
  def flag(b: Boolean, c: Char): Unit = println("" + b + " " + c)
  def main(args: Array[String]): Unit =
    say("n")
    println("a" + bang("xy"))
    println(bang("p") + bang("q"))
    val s = "xy"
    var t: String = "z"
    t = t + s
    t += 1
    println(t)
    val half = (d: Double) => d < 2.5
    println(if half(1.5) then "less" else "more")
    println("top " + top)
    val f = (u: String) => println("f " + u)
    f("xy")
    same("a" + "x", "ax")
    same("ax", "bx")
    differ("a" + "x", "ax")
    flag(1 < 2, 'q')
    println(!(s == t))
"#,
        )],
        "evaluated n\naxy!\np!q!\nzxy1\nless\ntop top\nf xy\ntrue\nfalse\nfalse\ntrue q\ntrue\n",
    );
}

/// The expected output is that of Scala 3.5.0.
#[test]
fn a_field_of_a_class_is_read_through_any_expression() {
    assert_program_prints(
        &[(
            "Main.scala",
            r#"class Ap(val n: Int)
class Box(val a: Ap)
case class CB(a: Ap)
trait T { def n: Int }
class Im(val n: Int) extends T
class G[A](val v: A, val n: Int)
object O { val g = new Ap(11); val gt: Ap = new Ap(12) }
object Main {
  val top = new Ap(1)
  var tv = new Ap(2)
  def pick(b: Boolean): Ap = if (b) new Ap(13) else new Ap(14)
  def infer(k: Int) = new Ap(k)
  def main(args: Array[String]): Unit = {
    println("top " + top.n); println("tv " + tv.n)
    println("O.g " + O.g.n); println("O.gt " + O.gt.n)
    println("box " + new Box(new Ap(3)).a.n)
    println("cb " + CB(new Ap(4)).a.n)
    val t: T = new Im(5); println("trait " + t.n)
    val g = new G("s", 6); println("generic " + g.n)
    println("pick " + pick(true).n)
    println("infer " + infer(15).n)
    val c = if (args.length == 0) new Ap(7) else new Ap(8); println("if " + c.n)
    val m = args.length match { case 0 => new Ap(9); case _ => new Ap(10) }; println("match " + m.n)
    val f = (x: Ap) => x.n; println("lambda " + f(new Ap(16)))
    val h = (k: Int) => new Ap(k); println("lamres " + h(17).n)
    Some(new Ap(18)) match { case Some(x) => println("some " + x.n); case None => () }
    val (p, q) = (new Ap(19), 1); println("tuple " + p.n)
    lazy val z = new Ap(20); println("lazy " + z.n)
    var w = new Ap(21); w = new Ap(22); println("var " + w.n)
    val e: Any = new Ap(23); e match { case y: Ap => println("typed " + y.n); case _ => () }
    val b = { val i = 24; new Ap(i) }; println("block " + b.n)
  }
}
"#,
        )],
        "top 1\ntv 2\nO.g 11\nO.gt 12\nbox 3\ncb 4\ntrait 5\ngeneric 6\npick 13\ninfer 15\nif 7\nmatch 9\nlambda 16\nlamres 17\nsome 18\ntuple 19\nlazy 20\nvar 22\ntyped 23\nblock 24\n",
    );
}

/// `l op= r` writes to a variable, a field, an element and a member of any receiver, and runs
/// the receiver and the arguments once. The expected output is that of Scala 3.5.0.
#[test]
fn a_compound_assignment_writes_to_the_place_on_its_left() {
    assert_program_prints(
        &[(
            "Main.scala",
            r#"class Ap(val n: Int, var m: Int) {
  var s = "a"; var d = 1.5; var t: Double = 2.0; var on = true
  val xs = new Array[Int](3)
  def mk(n: Int): Array[Int] = new Array[Int](n)
  def bump(): Unit = { m += 1; this.m *= 3; s += "!"; d += 1 }
}
class Outer(val ap: Ap) { var inner: Ap = ap; def get(): Ap = { println("get"); ap } }
class Grid(w: Int) {
  private var cell = 0
  def apply(x: Int, y: Int): Int = cell + y * w + x
  def update(x: Int, y: Int, v: Int): Unit = { println(x * 10 + y); cell = v }
}
class Buf { var sum = 0; def +=(x: Int): Unit = { sum = sum + x } }
class Vec(val x: Int) { def +(o: Vec): Vec = new Vec(x + o.x) }
class Prop { private var h = 1; def p: Int = h; def p_=(v: Int): Unit = { println("set"); h = v } }
object G { var c = 1; var s: String = "g"; def f(): Unit = { c += 4; c -= 1 } }
object Main {
  var top = 10
  def id(a: Ap): Ap = { println("id"); a }
  def ix(i: Int): Int = { println("ix"); i }
  def rhs(i: Int): Int = { println("rhs"); i }
  def main(args: Array[String]): Unit = {
    val a = new Ap(4, 1)
    a.m = 9
    a.m += 1; println(a.m)
    a.m -= 3; println(a.m)
    a.m *= 2 + 3; println(a.m)
    a.m /= 2; println(a.m)
    a.m %= 7; println(a.m)
    a.m <<= 4; println(a.m)
    a.m >>= 1; println(a.m)
    a.m |= 1; println(a.m)
    a.m &= 13; println(a.m)
    a.m ^= 5; println(a.m)
    a.s += "b"; a.s += 1; println(a.s + "|")
    a.d += 1; a.d *= 2; println((a.d + 0.0).toInt)
    a.t += 0.5; a.t += 3; println((a.t * 10).toInt)
    a.t = 4; println((a.t * 10).toInt); a.on &&= false; println(if (a.on) "on" else "off")
    a.bump(); println(a.m)
    val o = new Outer(a)
    o.ap.m += 5; println(a.m)
    o.get().m += rhs(1); println(a.m)
    o.inner.m = 3; println(a.m)
    id(a).m += rhs(2); println(a.m)
    (if (a.n > 1) a else o.inner).m -= 1; println(a.m)
    val arr = new Array[Int](3)
    arr(1) = 5
    arr(ix(1)) += rhs(2); arr(1) *= 3; println(arr(1))
    a.xs(1) = 4; a.xs(1) += 2; println(a.xs(1)); println(a.mk(3).length)
    val ds = new Array[Double](2)
    ds(0) = 1.5
    ds(0) += 1; println((ds(0) + 0.0).toInt)
    val g = new Grid(3)
    g(1, 2) = 4
    g(ix(1), ix(2)) += rhs(3); println(g(1, 2))
    val b = new Buf
    b += 4; b += 5; println(b.sum)
    var v = new Vec(1)
    v += new Vec(6); println(v.x)
    val p = new Prop
    p.p = 5
    p.p += 2; println(p.p)
    G.c += 2; println(G.c)
    G.f(); println(G.c)
    G.s += "x"; println(G.s)
    top += 1 * 2 + 3; println(top)
    var n = 7
    n %= 4; println(n)
    n += 2 * n + 1; println(n)
    var l = List(2)
    l ::= 1; println(l.head)
  }
}
"#,
        )],
        &[
            "10 7 35 17 3 48 24 25 9 12 ab1| 5 55 40 off 39",
            "44 get rhs 45 3 id rhs 5 4 ix rhs 21 6 3 2 12 ix",
            "ix rhs 12 21 9 7 set set 7 3 6 gx 15 3 10",
            "1",
            "",
        ]
        .join(" ")
        .replace(' ', "\n"),
    );
}

/// An assignment that cannot be lowered is an error with its position, never a no-op.
#[test]
fn an_assignment_to_an_unknown_target_is_an_error() {
    for (defs, stmts, target) in [
        ("", "val v = 3; v += 1", "v"),
        ("val v = 3", "Main.v += 1", "Main.v"),
        ("class C(val n: Int)", "val c = new C(1); c.n += 1", "c.n"),
        ("class C(val n: Int)", "val c = new C(1); c.n = 1", "c.n"),
        ("case class P(x: Int)", "val p = P(1); p.x += 1", "p.x"),
        ("case class P(x: Int)", "val p = P(1); p.x = 1", "p.x"),
        ("def f(): Int = 1", "f() += 1", "f()"),
        ("def f(): Int = 1", "f() = 1", "f()"),
        (
            "class C(var n: Boolean)",
            "val c = new C(true); c.n ++= 1",
            "c.n",
        ),
        (
            "def g(): Int = 1\n  class C { var n = Main.g() }",
            "val c = new C; c.n += 1",
            "c.n",
        ),
        ("class C(val x: Int)", "var c = new C(1); c += 1", "c"),
        ("", "var a = 1; var b = 2; a + b += 1", "a"),
    ] {
        let src = format!(
            "object Main:\n  {defs}\n  def main(args: Array[String]): Unit =\n    {stmts}\n"
        );
        let err = compile_one("Main.scala", &src, true).expect_err(stmts);
        let wanted = format!(": unsupported assignment target `{target}`");
        assert!(err.ends_with(&wanted), "{stmts}: {err}");
        let line = defs.matches('\n').count() + 4;
        assert!(err.contains(&format!("{line}:")), "{stmts}: {err}");
    }
}

/// `C.this` is the instance of `C`, also in a class inside its methods. The expected output is
/// that of Scala 3.5.0.
#[test]
fn a_qualified_this_names_the_instance_of_its_class() {
    assert_program_prints(
        &[(
            "Main.scala",
            r#"trait Run { def run(): Unit }
class C(val n: Int) {
  var x = 1
  def twice(): Int = C.this.x * 2
  def f(): Unit = {
    C.this.x += 4
    println(C.this.x)
    println(x)
    println(C.this.n + C.this.twice())
  }
  def g(): Run = new Run {
    var x = 7
    def run(): Unit = {
      println(this.x)
      C.this.x += x
      println(C.this.x)
      C.this.x = 3
      println(x)
      println(C.this.twice())
    }
  }
}
case class P(a: Int) { def b: Int = P.this.a + 1 }
object Main {
  def main(args: Array[String]): Unit = {
    val c = new C(10)
    c.f()
    c.g().run()
    println(c.x)
    println(P(4).b)
  }
}
"#,
        )],
        "5\n5\n20\n7\n12\n7\n6\n3\n5\n",
    );
}

/// The instance of an outer class that is not captured is an error, never another instance.
#[test]
fn a_qualified_this_of_an_unknown_class_is_an_error() {
    let src = "object Main:\n  class C { var x = 1; def f(): Int = D.this.x }\n  def main(args: Array[String]): Unit = println(new C().f())\n";
    let err = compile_one("Main.scala", src, true).expect_err("an unknown class");
    assert_eq!(
        err.rsplit(": ").next(),
        Some("unsupported expression `SimpleRef`")
    );
}

/// `v(i)` for a value that is not a function. The expected output is that of Scala 3.5.0.
#[test]
fn a_value_is_applied_by_its_type() {
    assert_program_prints(
        &[(
            "Main.scala",
            r#"class Add(n: Int) { def apply(x: Int): Int = x + n }
class Holder(val f: Int => Int, val add: Add) {
  val cells = new Array[Int](2)
  def run(): Int = { cells(1) = 5; cells(1) + f(1) + add(10) }
}
object Main {
  def main(args: Array[String]): Unit = {
    val add = new Add(3)
    println(add(4))
    val h = new Holder((x: Int) => x * 2, add)
    println(h.run())
    val ds = new Array[Double](1)
    ds(0) = 2.5
    println((ds(0) * 2).toInt)
    var g = (x: Int) => x + 1
    println(g(1))
  }
}
"#,
        )],
        "7\n20\n5\n2\n",
    );
}

/// The expected output is that of Scala 3.5.0.
#[test]
fn a_method_of_an_anonymous_class_writes_a_captured_variable() {
    assert_program_prints(
        &[(
            "Main.scala",
            r#"trait Run { def run(): Unit }
object Main {
  def main(args: Array[String]): Unit = {
    var n = 10
    var s = "a"
    var d = 1.5
    val step = 3
    val r = new Run { def run(): Unit = { n += 1; n *= 2; n = n + 1; s += "b"; d *= 2; d += step } }
    r.run(); println(n)
    r.run(); println(n)
    println(s + "|")
    println((d * 2).toInt)
    n = 1
    r.run(); println(n)
  }
}
"#,
        )],
        "23\n49\nabb|\n30\n5\n",
    );
}
