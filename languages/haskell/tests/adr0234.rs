//! Root ADR 0234: the executables of `mimoid-hs` report runtime failures.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const OVERFLOW: &str = "mimoid: runtime error 6: numeric overflow\n";

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0234_hs_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Compiles `src` in `dir` with `args` and returns the path of the output.
fn build(dir: &Path, src: &str, args: &[&str]) -> PathBuf {
    let (source, output) = (dir.join("Main.hs"), dir.join("out"));
    fs::write(&source, src).expect("write source");
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .arg(&source)
        .args(args)
        .arg("-o")
        .arg(&output)
        .output()
        .expect("run mimoid-hs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    output
}

/// Runs `main`, with the standard output going through a pipe.
fn run(tag: &str, main: &str) -> Output {
    let dir = temp_dir(tag);
    let src = format!(
        "module Main where\nimport Data.Bits\nimport System.Exit\nmain :: IO ()\nmain = {main}\n"
    );
    let exe = build(&dir, &src, &[]);
    let out = Command::new(exe).output().expect("run the program");
    let _ = fs::remove_dir_all(&dir);
    out
}

#[test]
fn adr0234_i1_haskell_executable() {
    for (tag, main, code, stdout, stderr) in [
        (
            "overflow",
            "putStrLn \"a\" >> print (shiftL 1 4294967296 > (0 :: Integer))",
            70,
            "a\n",
            Some(OVERFLOW),
        ),
        (
            "cyclic",
            "putStrLn \"a\" >> print (let x = x + 1 :: Int in x)",
            70,
            "a\n",
            Some("mimoid: runtime error 3: cyclic thunk\n"),
        ),
        (
            "cyclic_top",
            "putStrLn \"a\" >> print x\n\nx :: Int\nx = x + 1",
            70,
            "a\n",
            Some("mimoid: Main.x depends on its own value\n"),
        ),
        ("print", "print 1", 0, "1\n", Some("")),
        ("error", "error \"x\"", 1, "", None),
        ("exit", "exitWith (ExitFailure 3)", 3, "", Some("")),
    ] {
        let out = run(tag, main);
        assert_eq!(out.status.code(), Some(code), "{tag}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), stdout, "{tag}");
        if let Some(stderr) = stderr {
            assert_eq!(String::from_utf8_lossy(&out.stderr), stderr, "{tag}");
        }
    }
}

#[test]
fn adr0234_i3_haskell_library_does_not_exit() {
    let dir = temp_dir("lib");
    let src = "module Main where\nimport Data.Bits\n\nbig :: Int -> Int\nbig n = fromInteger (shiftL 1 n)\n";
    let lib = build(&dir, src, &["--emit", "staticlib", "--export", "big"]);
    let bytes = fs::read(lib).expect("read library");
    let _ = fs::remove_dir_all(&dir);
    let name = b"__mimoid_runtime_fail";
    assert!(!bytes.windows(name.len()).any(|w| w == name));
}
