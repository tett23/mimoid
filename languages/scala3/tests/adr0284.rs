//! ADR 0284: an executable starts at an entry point. The outputs are those of `scala-cli` 1.5.0.
#![cfg(unix)]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mimoid_adr0284_{tag}_{}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    /// Makes an executable of `source` with the CLI.
    fn build(&self, source: &str) -> Output {
        let path = self.0.join("Prog.scala");
        fs::write(&path, source).expect("write source");
        Command::new(env!("CARGO_BIN_EXE_mimoid-scala3"))
            .arg(&path)
            .arg("-o")
            .arg(self.0.join("prog"))
            .output()
            .expect("run mimoid-scala3")
    }

    fn assert_prints(&self, source: &str, want: &str) {
        let built = self.build(source);
        assert!(built.status.success(), "{source}\n{built:?}");
        let out = Command::new(self.0.join("prog")).output().expect("run");
        assert_eq!(out.status.code(), Some(0), "{source}\n{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), want, "{source}");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn adr0284_i1_main_functions_run() {
    let dir = TempDir::new("i1");
    for (source, want) in [
        ("@main def run(): Unit = println(2)\n", "2\n"),
        ("@scala.main def run(): Unit = println(4)\n", "4\n"),
        (
            "package a.b\nobject O { @main def go(): Unit = println(3) }\n",
            "3\n",
        ),
        ("@main def main(): Unit = println(8)\n", "8\n"),
        ("@main def run(): Int = { println(6); 7 }\n", "6\n"),
        (
            "@main def run(): Unit = println(main())\ndef main(): Int = 7\n",
            "7\n",
        ),
        ("def main(args: Array[String]): Unit = println(2)\n", "2\n"),
        (
            "object M { def main(args: Array[String]): Unit = println(5) }\n",
            "5\n",
        ),
    ] {
        dir.assert_prints(source, want);
    }
}

#[test]
fn adr0284_i2_entry_errors_name_the_reason() {
    let dir = TempDir::new("i2");
    for (source, want) in [
        (
            "@main def a(): Unit = println(1)\n@main def b(): Unit = println(2)\n",
            "several main functions: a, b",
        ),
        (
            "object A { def main(args: Array[String]): Unit = println(1) }\n\
             object B { def main(args: Array[String]): Unit = println(2) }\n",
            "several main functions: A.main, B.main",
        ),
        (
            "def main(): Unit = println(1)\n",
            "no entry point: the first source file has no main function",
        ),
        (
            "@main def run(n: Int): Unit = println(n)\n",
            "unsupported: the @main function `run` has parameters",
        ),
    ] {
        let out = dir.build(source);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && stderr.contains(want),
            "{source}\n{stderr}"
        );
        assert!(!stderr.contains("shim.c"), "{source}\n{stderr}");
    }
}

/// Only Linux lets a function of the program replace `malloc` of the C library.
#[test]
fn adr0284_i3_source_names_do_not_replace_c_functions() {
    TempDir::new("i3").assert_prints(
        "def malloc(n: Int): Int = n + 1\ndef write(n: Int): Int = n + 2\n\
         object M { def main(args: Array[String]): Unit = println(malloc(1) + write(2)) }\n",
        "6\n",
    );
}
