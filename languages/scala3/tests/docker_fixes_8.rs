//! Round 8 regression tests for ScalaCheck `Seed.scala` and Cats `releaseNotes.scala` gaps:
//! - Companion private `case class apply` vs overloaded `def apply` collision & private access
//! - 32-bit hex literal sign extension (`0xf1ea5eed.toLong`, `0xffffffff.toLong`)
//! - `Vector.toArray`, `List.toArray`, `new String(chars)`, tuple destructuring `val (d, s) = ...`
//! - `List.sliding`, `Iterator.{map, filter, zipWithIndex}`, `List.{zipWithIndex, indexOf, groupBy, sortBy}`
//! - `String.{trim, stripMargin, replaceAll, r}`, dynamic `Regex` `unapplySeq` in `List(...)` patterns
//! - `main(args: Array[String])` CLI argument passing

use mimoid::{CompileOptions, link_frontend_modules};
use mimoid_lang_common::cli::{
    compile_program, compile_to_host_native_exe_with_options, host_target,
};
use mimoid_scala3::lower::FRONTEND;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "mimoid_scala3_{prefix}_{}_{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn compile_files(files: &[(&str, &str)]) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    let inputs: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs).expect("compile")
}

fn run_native_exe_with_args(
    mods: &[mimoid::frontend_ir::FrontendCoreModule],
    args: &[&str],
    expected: &str,
) {
    let linked = link_frontend_modules(mods).expect("link");
    let tmp = TempDir::new("native8");
    for optimize in [false, true] {
        let exe = tmp.path().join(if optimize { "bin_opt" } else { "bin" });
        let opts = CompileOptions {
            optimize,
            target: host_target(),
            ..CompileOptions::default()
        };
        compile_to_host_native_exe_with_options(&linked, &opts, &exe)
            .expect("compile host native exe");
        let out = Command::new(&exe)
            .args(args)
            .output()
            .expect("run native exe");
        assert!(
            out.status.success(),
            "native optimize={optimize} failed: status={:?}, stderr={}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            stdout, expected,
            "stdout mismatch for optimize={optimize}: {stdout}"
        );
    }
}

fn run_native_exe(mods: &[mimoid::frontend_ir::FrontendCoreModule], expected: &str) {
    run_native_exe_with_args(mods, &[], expected);
}

fn escape_scala_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[test]
fn companion_private_case_class_apply_and_overload_with_seed_primitives() {
    let lib = r#"
package rng {
  sealed abstract class Seed {
    protected val a: Long
    protected val b: Long
    protected val c: Long
    protected val d: Long
    def next: Seed
    def reseed(n: Long): Seed
    def long: (Long, Seed) = (a + d, next)
    def double: (Double, Seed) = ((long._1 >>> 11) * 1.1102230246251565e-16, next)
    def tag: String
  }

  object Seed {
    private case class apply(a: Long, b: Long, c: Long, d: Long) extends Seed {
      def next: Seed = {
        val e = a - ((b << 7) | (b >>> 57))
        val a1 = b ^ ((c << 13) | (c >>> 51))
        val b1 = c + ((d << 37) | (d >>> 27))
        val c1 = d + e
        val d1 = e + a
        Seed.apply(a1, b1, c1, d1)
      }
      def reseed(n: Long): Seed = {
        val chars = Vector('s', '=', '1').toArray
        val prefix = new String(chars)
        val extra = List('+', '2').toArray
        val suffix = new String(extra)
        if n == 0L then this else Seed.apply(a ^ n, b, c, d)
      }
      def tag: String = s"${a}:${d}"
    }

    def apply(s: Long): Seed = {
      val init = Seed.apply(0xf1ea5eed.toLong, s, s, s)
      var cur: Seed = init
      var i = 0
      while i < 5 do {
        cur = cur.next
        i += 1
      }
      cur
    }

    def fromLongs(xs: Array[Long]): Seed =
      new apply(xs(0), xs(1), xs(2), xs(3))
  }
}
"#;
    let main = r#"
import rng.Seed

object Main {
  def main(args: Array[String]): Unit = {
    val s1 = Seed(42L)
    val s2 = s1.next
    val (x, s3) = s2.double
    val s4 = s3.reseed(0xffffffff.toLong)
    val arr = Vector('a', 'b', 'c').toArray
    println(s1.tag)
    println(s2.tag)
    println(s4.tag)
    println(x >= 0.0 && x < 1.0)
    println(new String(arr))
    println(0xf1ea5eed.toLong)
    println(0xffffffff.toLong)
    println(Seed.fromLongs(Array(1L, 2L, 3L, 4L)).tag)
  }
}
"#;
    let mods = compile_files(&[("Main.scala", main), ("Seed.scala", lib)]);
    run_native_exe(
        &mods,
        "-7329329636288332367:2395882792302917026\n-7281432148300811875:-4754304889326497357\n8741794669989725189:-37236907278749510\ntrue\nabc\n-236298515\n-1\n1:4\n",
    );
}

#[test]
fn regex_extractors_sliding_group_by_sort_by_and_cli_args() {
    let tmp = TempDir::new("rn_input");
    let data_path = tmp.path().join("notes.txt");
    let sample = "\
  * First change *binary-breaking*
  [#101](https://example.com/101) by @alice
  * Second item *bug-fix*
  [#102](https://example.com/102) by @bob
  * Third item *binary-breaking*
  [#103](https://example.com/103) by @carol
";
    fs::write(&data_path, sample).expect("write notes file");

    let src = r####"
import scala.io.Source

object Main {
  case class PR(title: String, label: String, num: String, user: String) {
    def render: String = s"[#$num] $title ($label) by @$user"
  }

  def main(args: Array[String]): Unit = {
    val pairs = Source
      .fromFile(args(0))
      .getLines()
      .toList
      .map(_.trim)
      .filterNot(_.isEmpty)
      .sliding(2)
      .zipWithIndex
      .filter(_._2 % 2 == 0)
      .map(_._1)

    val labels = List("bug-fix", "binary-breaking")
    val headReg = "\\*\\s+(.*)\\s+\\*(binary-breaking|bug-fix)\\*".r
    val tailReg = "\\[#([0-9]+)\\]\\([^)]+\\)\\s+by\\s+@(\\S+)".r

    val parsed = pairs.map {
      case List(headReg(title, label), tailReg(num, user)) =>
        PR(title, label, num, user)
    }.toList

    val out = parsed
      .groupBy(_.label)
      .toList
      .sortBy(p => labels.indexOf(p._1))
      .map { case (label, items) =>
        s"""### ${items.length} $label
           |${items.map(_.render).mkString("\n")}""".stripMargin
      }
      .mkString("\n")

    println(parsed.length)
    println(List(10, 20, 30).sliding(2).map(_.mkString(",")).toList.mkString(";"))
    println("a  b\tc".replaceAll("\\s+", "-"))
    println(labels.zipWithIndex.map { case (l, i) => s"$i:$l" }.mkString(","))
    println(out)
  }
}
"####;
    let mods = compile_files(&[("Main.scala", src)]);
    let arg = data_path.to_str().expect("utf8 path");
    run_native_exe_with_args(
        &mods,
        &[arg],
        "3\n10,20;20,30\na-b-c\n0:bug-fix,1:binary-breaking\n### 1 bug-fix\n[#102] Second item (bug-fix) by @bob\n### 2 binary-breaking\n[#101] First change (binary-breaking) by @alice\n[#103] Third item (binary-breaking) by @carol\n",
    );
}

#[test]
fn sliding_and_regex_validation_and_empty_args() {
    let src = format!(
        r#"
object Main {{
  def main(args: Array[String]): Unit = {{
    println(args.length)
    val r = "([a-z]+)-([0-9]+)".r
    val m1 = "abc-42" match {{
      case r(w, n) => s"$w=$n"
      case _ => "none"
    }}
    val m2 = "nope" match {{
      case r(w, n) => s"$w=$n"
      case _ => "none"
    }}
    println(m1)
    println(m2)
    println("empty".matches("{}"))
    try {{
      List(1, 2).sliding(0)
      println("unreachable")
    }} catch {{
      case e: IllegalArgumentException => println(e.getMessage)
    }}
  }}
}}
"#,
        escape_scala_str("emp.*")
    );
    let mods = compile_files(&[("Main.scala", &src)]);
    run_native_exe(&mods, "0\nabc=42\nnone\ntrue\nsize must be positive\n");
}
