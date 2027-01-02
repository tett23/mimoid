//! Round 7 regression tests for Scala 3 JDK / runtime gaps:
//! `Thread.sleep`, `System.currentTimeMillis`/`nanoTime`, `scala.util.Random`,
//! `sys.props`/`sys.env` + `java.nio.file.Path`, and `scala.io.Source`.

use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use mimoid_lang_common::cli::{
    compile_program, compile_to_host_native_exe_with_options, host_target,
};
use mimoid_lang_common::harness::{assert_e2e_without_and_with_optimization, run_wasm_in_worker};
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

fn run_native_exe(mods: &[mimoid::frontend_ir::FrontendCoreModule], expected: &str) {
    let linked = link_frontend_modules(mods).expect("link");
    let tmp = TempDir::new("native");
    for optimize in [false, true] {
        let exe = tmp.path().join(if optimize { "bin_opt" } else { "bin" });
        let opts = CompileOptions {
            optimize,
            target: host_target(),
            ..CompileOptions::default()
        };
        compile_to_host_native_exe_with_options(&linked, &opts, &exe)
            .expect("compile host native exe");
        let out = Command::new(&exe).output().expect("run native exe");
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

fn escape_scala_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[test]
fn thread_sleep_delays_and_validates_bounds() {
    let src = r#"
object Main {
  def main(args: Array[String]): Unit = {
    Thread.sleep(0L)
    val t0 = System.nanoTime()
    Thread.sleep(25L)
    val t1 = System.nanoTime()
    println(t1 - t0 >= 15000000L)

    java.lang.Thread.sleep(5L, 500000)
    val t2 = System.nanoTime()
    println(t2 - t1 >= 3000000L)

    try {
      Thread.sleep(-1L)
      println("unreachable")
    } catch {
      case e: IllegalArgumentException => println(e.getMessage)
    }

    try {
      java.lang.Thread.sleep(0L, 1000000)
      println("unreachable")
    } catch {
      case e: IllegalArgumentException => println(e.getMessage)
    }
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    run_native_exe(
        &mods,
        "true\ntrue\ntimeout value is negative\nnanosecond timeout value out of range\n",
    );
}

#[test]
fn system_current_time_millis_and_mem_barrier_style_timing() {
    let src = r#"
import java.util.concurrent.atomic.AtomicLong

object Main {
  val atomicCount = new AtomicLong(0L)

  def time(name: String)(f: => Unit): Unit = {
    val t0 = System.currentTimeMillis()
    f
    val t1 = java.lang.System.currentTimeMillis
    println(name + ":" + (t1 >= t0) + ":" + (t0 > 1700000000000L && t0 < 4000000000000L))
  }

  def main(args: Array[String]): Unit = {
    val n0 = System.nanoTime()
    val n1 = java.lang.System.nanoTime
    println(n0 > 0L && n1 >= n0)
    time("Atomic") {
      var i = 0L
      while i < 100L do {
        atomicCount.incrementAndGet()
        i += 1L
      }
    }
    println(atomicCount.get())
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    assert_e2e_without_and_with_optimization(&mods, "true\nAtomic:true:true\n100\n");
}

#[test]
fn scala_util_random_matches_jvm_and_is_non_constant() {
    let src = r#"
import scala.util.Random

object Main {
  def main(args: Array[String]): Unit = {
    val r = new Random(42L)
    println(r.nextLong())
    println(r.nextInt())
    println(r.nextInt(100))
    println(r.nextBoolean())
    println(r.nextDouble())

    val j = new java.util.Random(42L)
    println(j.nextLong())

    val a = scala.util.Random.nextLong()
    val b = scala.util.Random.nextLong()
    println(a != b)

    val r1 = new Random()
    val r2 = new Random()
    println(r1.nextLong() != r2.nextLong())
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    assert_e2e_without_and_with_optimization(
        &mods,
        "-5025562857975149833\n-1360544799\n84\nfalse\n0.9420735430282128\n-5025562857975149833\ntrue\ntrue\n",
    );
}

#[test]
fn sys_props_env_and_source_info_file_resolver() {
    let resolver = r#"
package chisel3.internal.sourceinfo

import java.io.File.separatorChar
import java.nio.file.Path

private[internal] object SourceInfoFileResolver {
  def sanitizePath(path: String): String = {
    if (path.isEmpty) path
    else if (path.last != separatorChar) path + separatorChar
    else path
  }

  def resolve(source: Path, macroSettings: List[String] = Nil): String = {
    val userDir = sys.props.get("user.dir")
    val projectRoot = macroSettings.reverseIterator.collectFirst {
      case setting if setting.startsWith("chisel.project.root=") =>
        setting.stripPrefix("chisel.project.root=")
    }
      .orElse(sys.props.get("chisel.project.root"))
    val root = projectRoot.orElse(userDir).map(sanitizePath)

    root.map(r => source.toRealPath().toString.stripPrefix(r)).getOrElse(source.toString)
  }
}
"#;
    let tmp = TempDir::new("chisel");
    let sub = tmp.path().join("src");
    fs::create_dir_all(&sub).expect("create sub dir");
    let file = sub.join("Foo.scala");
    fs::write(&file, "object Foo\n").expect("write Foo.scala");

    let main = format!(
        r#"
package chisel3.internal.sourceinfo

import java.nio.file.Path

object Main {{
  def main(args: Array[String]): Unit = {{
    println(sys.props.get("user.dir").isDefined)
    println(sys.props.get("file.separator").getOrElse(""))
    println(sys.env.get("PATH").isDefined)

    val p = Path.of("{}")
    val root = Path.of("{}").toRealPath().toString
    println(SourceInfoFileResolver.resolve(p, List("chisel.project.root=/nope", "chisel.project.root=" + root)))
    sys.props.update("chisel.project.root", root)
    println(SourceInfoFileResolver.resolve(p, Nil))
  }}
}}
"#,
        escape_scala_str(&file.to_string_lossy()),
        escape_scala_str(&tmp.path().to_string_lossy()),
    );

    let mods = compile_files(&[
        ("Main.scala", &main),
        ("SourceInfoFileResolver.scala", resolver),
    ]);
    run_native_exe(&mods, "true\n/\ntrue\nsrc/Foo.scala\nsrc/Foo.scala\n");
}

#[test]
fn scala_io_source_from_string_and_from_file() {
    let str_src = r#"
import scala.io.Source

object Main {
  def main(args: Array[String]): Unit = {
    println(Source.fromString("").getLines().toList.length)
    println(Source.fromString("a\nb\n").getLines().toList.mkString("|"))
    println(Source.fromString("a\r\nb\rc").getLines().toList.mkString("|"))
    println(Source.fromString("\n").getLines().toList.length)
    val s = Source.fromString("hello")
    println(s.mkString)
    s.close()
  }
}
"#;
    let str_mods = compile_files(&[("Main.scala", str_src)]);
    assert_e2e_without_and_with_optimization(&str_mods, "0\na|b\na|b|c\n1\nhello\n");

    let tmp = TempDir::new("source_file");
    let data_path = tmp.path().join("notes.txt");
    let content = "alpha\n  42  \nbeta\r\n\ngamma\n";
    fs::write(&data_path, content).expect("write notes.txt");

    let file_src_for = |path_lit: &str| {
        format!(
            r#"
import java.io.FileNotFoundException
import scala.io.Source

object Main {{
  def main(args: Array[String]): Unit = {{
    val src = Source.fromFile("{}")
    val lines = src.getLines().toList.filterNot(_.matches("^\\s*\\d*\\s*$"))
    src.close()
    println(lines.mkString("|"))
    try {{
      Source.fromFile("/nonexistent/mimoid_missing_file.txt")
      println("unreachable")
    }} catch {{
      case _: FileNotFoundException => println("missing")
    }}
  }}
}}
"#,
            escape_scala_str(path_lit)
        )
    };

    // Native check against real filesystem path.
    let native_src = file_src_for(&data_path.to_string_lossy());
    let native_mods = compile_files(&[("Main.scala", &native_src)]);
    run_native_exe(&native_mods, "alpha|beta|gamma\nmissing\n");

    // WASM check via virtual file map (`run_wasm_in_worker`).
    let wasm_src = file_src_for("notes.txt");
    let wasm_mods = compile_files(&[("Main.scala", &wasm_src)]);
    let linked = link_frontend_modules(&wasm_mods).expect("link wasm");
    let wasm_out = compile_frontend_core(
        &linked,
        &CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::StaticLib,
            ..CompileOptions::default()
        },
    )
    .expect("compile wasm");
    let out = run_wasm_in_worker(&wasm_out.artifact, &[("notes.txt", &data_path)]);
    assert!(
        out.status.success(),
        "wasm failed: status={:?}, stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "alpha|beta|gamma\nmissing\n"
    );
}

#[test]
fn unused_host_effects_are_not_declared() {
    let src = r#"
object Main {
  def main(args: Array[String]): Unit = {
    println("ok")
  }
}
"#;
    let mods = compile_files(&[("Main.scala", src)]);
    let ops: Vec<&str> = mods
        .iter()
        .flat_map(|m| m.host_effects.iter().map(|h| h.op.as_str()))
        .collect();
    for unexpected in [
        "rt_monotonic_now",
        "rt_realtime_now",
        "rt_thread_delay",
        "rt_does_file_exist",
        "rt_file_size",
        "rt_read_file_into",
        "rt_env_into",
        "rt_cwd_into",
        "rt_home_into",
        "rt_realpath_into",
    ] {
        assert!(
            !ops.contains(&unexpected),
            "unused host effect {unexpected} declared in {ops:?}"
        );
    }
}
