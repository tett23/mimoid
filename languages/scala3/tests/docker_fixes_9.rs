//! Round 9 regression tests for Scala 3 overload resolution, companion inheritance,
//! companion `apply` precedence, and missing implicit constructor argument rejection.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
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

fn compile_single(src: &str) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.scala"), src)]).expect("compile")
}

#[test]
fn auxiliary_ctor_generic_array_overload_t01() {
    let src = r#"
class AC[A](val xs: Array[A], val o: Int) { def this(xs: Array[A]) = this(xs, 9) }
final class B(u: AC[Byte]) {
  def this(x: Array[Byte]) = this(new AC(x))
  def this(x: Array[Byte], o: Int) = this(new AC(x, o))
  def g: Int = u.o
}
@main def run(): Unit =
  println(new B(Array[Byte](1.toByte), 2).g)
"#;
    let mods = compile_single(src);
    assert_e2e_without_and_with_optimization(&mods, "2\n");
}

#[test]
fn auxiliary_ctor_int_widening_to_long_t05() {
    let src = r#"
class T(val n: Long, val s: String) { def this(s: String) = this(1, s) }
@main def run(): Unit = println(new T("a").n)
"#;
    let mods = compile_single(src);
    assert_e2e_without_and_with_optimization(&mods, "1\n");
}

#[test]
fn auxiliary_ctor_subtype_conformance_t06() {
    let src = r#"
trait A { def v: Int }
class B(val v: Int) extends A
class H(val a: A, val k: Int) { def this(n: Int) = this(new B(n), 0) }
@main def run(): Unit = println(new H(5).a.v)
"#;
    let mods = compile_single(src);
    assert_e2e_without_and_with_optimization(&mods, "5\n");
}

#[test]
fn auxiliary_ctor_either_subtype_t09() {
    let src = r#"
class J(val d: Either[() => Int, String], val h: String) { def this(x: Int, h: String) = this(Left(() => x), h) }
@main def run(): Unit = println(new J(4, "h").h)
"#;
    let mods = compile_single(src);
    assert_e2e_without_and_with_optimization(&mods, "h\n");
}

#[test]
fn case_class_auxiliary_ctor_null_arg_s01() {
    let src = r#"
final case class D(message: String) extends RuntimeException(message) {
  def this() = this(null)
}
@main def run(): Unit =
  println(new D("x").message)
  println(new D().message == null)
"#;
    let mods = compile_single(src);
    assert_e2e_without_and_with_optimization(&mods, "x\ntrue\n");
}

#[test]
fn object_inherits_trait_when_companion_class_shares_name_t13() {
    let src = r#"
abstract class R { val n: Int }
trait Rs { def mk(u: Int): Int = u + 1 }
object R extends Rs { def go(u: Int): Int = mk(u) }
@main def run(): Unit = println(R.go(7))
"#;
    let mods = compile_single(src);
    assert_e2e_without_and_with_optimization(&mods, "8\n");
}

#[test]
fn companion_overloaded_apply_wins_over_non_case_class_ctor_s19() {
    let src = r#"
class Path(val s: String)
class Addr(val p: String)
object Addr {
  def apply(path: Path): Addr = apply(path.s)
  def apply(s: String): Addr = new Addr(s)
}
@main def run(): Unit = println(Addr(new Path("/x")).p)
"#;
    let mods = compile_single(src);
    assert_e2e_without_and_with_optimization(&mods, "/x\n");
}

#[test]
fn new_with_missing_implicit_arg_fails_emit_mcor_v1() {
    let src = r#"
trait B[F] { def op(a: F, b: F): F }
given ib: B[Int] with { def op(a: Int, b: Int): Int = a + b }
final class Ops[F](val self: F)(implicit val F: B[F]) { def twice: F = F.op(self, self) }
def mk[F](v: F)(implicit F0: B[F]): Ops[F] = new Ops[F](v)
@main def run(): Unit = println(mk(21).twice)
"#;
    let tmp = TempDir::new("v1_mcor");
    let src_path = tmp.path().join("Main.scala");
    let out_path = tmp.path().join("out.mcor");
    fs::write(&src_path, src).expect("write source");
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-scala3"))
        .arg(&src_path)
        .args(["--emit", "mcor", "-o"])
        .arg(&out_path)
        .output()
        .expect("run mimoid-scala3");
    assert!(
        !out.status.success(),
        "expected --emit mcor to fail when implicit constructor arg is missing"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unsupported expression `ConstrApp`"),
        "unexpected stderr: {stderr}"
    );
}
