//! Compares programs with what GHC 9.10.3 does with them.

use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::run_wasm_and_native;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

/// What GHC 9.10.3 does with a program.
enum Expected {
    Output(String),
    /// GHC rejects it. The text is a part of the message of mimoid.
    Error(String),
}

struct Program {
    name: String,
    source: String,
    expected: Expected,
}

fn programs(text: &str, prefix: &str) -> Vec<Program> {
    let all: Vec<Program> = text
        .split("\n=== ")
        .skip(1)
        .map(|block| {
            let (name, rest) = block.split_once('\n').expect("a program has a name");
            let (source, expected) = if let Some((s, o)) = rest.split_once("--- output\n") {
                (
                    s,
                    Expected::Output(format!("{}\n", o.trim_end_matches('\n'))),
                )
            } else {
                let (s, e) = rest
                    .split_once("--- error\n")
                    .expect("a program has a result");
                (s, Expected::Error(e.trim().to_owned()))
            };
            Program {
                name: name.to_owned(),
                source: source.to_owned(),
                expected,
            }
        })
        .filter(|p| p.name.starts_with(prefix))
        .collect();
    assert!(!all.is_empty(), "no program starts with '{prefix}'");
    all
}

/// The files of a program: `A.hs`, and one for each `--- file NAME` line in it. The module with
/// `main` has to come first.
fn files(source: &str) -> Vec<SourceText> {
    let mut parts = source.split("--- file ");
    let main = SourceText::utf8("A.hs", parts.next().unwrap_or_default());
    let others = parts.map(|part| {
        let (name, code) = part.split_once('\n').expect("a file has a name");
        SourceText::utf8(name.trim(), code)
    });
    std::iter::once(main).chain(others).collect()
}

/// Compares the programs whose names start with `prefix` with GHC, on wasm and natively.
pub fn check(text: &str, prefix: &str) {
    let mut wrong = String::new();
    for p in programs(text, prefix) {
        let compiled =
            compile_program_with_options(&files(&p.source), &HaskellCompileOptions::default());
        match (&p.expected, compiled) {
            (Expected::Output(want), Ok(out)) => {
                let (wasm, native) = run_wasm_and_native(&[out.core], false);
                for (target, got) in [("wasm", wasm), ("native", native)] {
                    let got = String::from_utf8_lossy(&got).into_owned();
                    if got != *want {
                        let _ = writeln!(wrong, "{} ({target}): {got:?}, not {want:?}", p.name);
                    }
                }
            }
            (Expected::Output(_), Err(e)) => {
                let _ = writeln!(wrong, "{}: {e}", p.name);
            }
            (Expected::Error(_), Ok(_)) => {
                let _ = writeln!(wrong, "{}: GHC rejects it", p.name);
            }
            (Expected::Error(part), Err(e)) => {
                if !e.contains(part.as_str()) {
                    let _ = writeln!(wrong, "{}: '{e}' does not say '{part}'", p.name);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// Compares all the programs of `text` with GHC, on wasm and natively, but compiles them only
/// once: each becomes a module, and one program runs their `main` after each other. They all have
/// an output, and none depends on the name of its module.
#[allow(dead_code)]
pub fn check_together(text: &str) {
    let programs = programs(text, "");
    let mut sources = Vec::new();
    let (mut imports, mut runs) = (String::new(), String::new());
    for (i, p) in programs.iter().enumerate() {
        let (pragmas, body): (Vec<&str>, Vec<&str>) = p
            .source
            .lines()
            .partition(|l| l.starts_with("{-# LANGUAGE"));
        let (pragmas, body) = (pragmas.join("\n"), body.join("\n"));
        let source = format!("{pragmas}\nmodule P{i} (main) where\n{body}\n");
        sources.push(SourceText::utf8(format!("P{i}.hs"), source));
        let _ = writeln!(imports, "import qualified P{i}");
        let _ = writeln!(runs, "  putStrLn \"=== {}\"\n  () <$ P{i}.main", p.name);
    }
    let main = format!("module Main where\n{imports}main :: IO ()\nmain = do\n{runs}");
    sources.insert(0, SourceText::utf8("Main.hs", main));
    let out = compile_program_with_options(&sources, &HaskellCompileOptions::default())
        .expect("the programs should compile");
    let (wasm, native) = run_wasm_and_native(&[out.core], false);
    let mut wrong = String::new();
    for (target, got) in [("wasm", wasm), ("native", native)] {
        let got = format!("\n{}", String::from_utf8_lossy(&got));
        let mut parts = got.split("\n=== ").skip(1);
        for p in &programs {
            let Expected::Output(want) = &p.expected else {
                panic!("{} has no output", p.name);
            };
            let part = parts.next().unwrap_or_default();
            let got = part.strip_prefix(&format!("{}\n", p.name)).unwrap_or(part);
            if got.trim_end_matches('\n') != want.trim_end_matches('\n') {
                let _ = writeln!(wrong, "{} ({target}): {got:?}, not {want:?}", p.name);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// Compares the program `tests/<file>` with the output of GHC, natively. The library for C
/// does not work on wasm (ADR 0184).
#[allow(dead_code)]
pub fn check_native(file: &str, expected: &str) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(file);
    let name = file.replace(['/', '.'], "_");
    let dir = std::env::temp_dir().join(format!("mimoid_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("main");
    let built = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .arg(source)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{file}: {errors}");
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{file}");
    assert!(out.status.success(), "{file}");
}
