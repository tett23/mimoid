//! ADR 0183: the syntax and the meaning of the GHC extensions that golem and peg-hs use.

use mimoid::TargetTriple;
use mimoid_hs::extensions::{HaskellExtensionScope, prepare_source_for};
use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::run_wasm_and_native;
use std::fmt::Write as _;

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

fn programs(prefix: &str) -> Vec<Program> {
    let all: Vec<Program> = include_str!("adr0183/programs.txt")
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

/// Compares the programs whose names start with `prefix` with GHC, on wasm and natively.
fn check(prefix: &str) {
    let mut wrong = String::new();
    for p in programs(prefix) {
        let compiled = compile_program_with_options(
            &[SourceText::utf8("A.hs", &p.source)],
            &HaskellCompileOptions::default(),
        );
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

#[test]
fn adr0183_i1_nested_bang_patterns() {
    check("i1 ");
}

#[test]
fn adr0183_i3_strict_data() {
    check("i3 ");
}

#[test]
fn adr0183_i4_line_and_file() {
    check("i4 ");
}

#[test]
fn adr0183_i10_numeric_literals() {
    check("i10 ");
}

#[test]
fn adr0183_a2_cases() {
    check("a2 cases");
}

#[test]
fn adr0183_a2_record_synonym_update() {
    check("a2 record synonym");
}

const HOSTS: &str = "{-# LANGUAGE CPP #-}
module Main where
os, arch :: String
#if defined(darwin_HOST_OS)
os = \"darwin\"
#endif
#if defined(linux_HOST_OS)
os = \"linux\"
#endif
#if defined(mingw32_HOST_OS)
os = \"mingw32\"
#endif
#if defined(wasi_HOST_OS)
os = \"wasi\"
#endif
#if defined(aarch64_HOST_ARCH)
arch = \"aarch64\"
#endif
#if defined(x86_64_HOST_ARCH)
arch = \"x86_64\"
#endif
#if defined(wasm32_HOST_ARCH)
arch = \"wasm32\"
#endif
main :: IO ()
main = putStrLn (os ++ arch)
";

#[test]
fn adr0183_i4_cpp_follows_the_target() {
    for target in TargetTriple::all() {
        let (os, arch) = match target {
            TargetTriple::Wasm32UnknownUnknown
            | TargetTriple::Wasm32Wasip1
            | TargetTriple::Wasm32Wasip2 => ("wasi", "wasm32"),
            TargetTriple::Aarch64AppleDarwin => ("darwin", "aarch64"),
            TargetTriple::Aarch64UnknownLinuxGnu => ("linux", "aarch64"),
            TargetTriple::X86_64UnknownLinuxGnu | TargetTriple::X86_64UnknownLinuxMusl => {
                ("linux", "x86_64")
            }
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => {
                ("mingw32", "x86_64")
            }
        };
        let src = SourceText::utf8("M.hs", HOSTS);
        let text = prepare_source_for(&src, &[], &[], Some(target))
            .unwrap()
            .text;
        let defined: Vec<&str> = text.lines().filter(|l| l.contains(" = \"")).collect();
        assert_eq!(
            defined,
            [format!("os = \"{os}\""), format!("arch = \"{arch}\"")],
            "{target:?}"
        );
        // The program that the options give the target compiles to the same branch.
        let options = HaskellCompileOptions {
            target: Some(target),
            ..HaskellCompileOptions::default()
        };
        assert!(
            compile_program_with_options(&[src], &options).is_ok(),
            "{target:?}"
        );
    }
}

/// `--target` decides the names, and a header's `__FILE__` and `__LINE__` are its own.
#[test]
fn adr0183_i4_the_command_line_passes_the_target() {
    let dir = std::env::temp_dir().join(format!("mimoid-adr0183-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("M.hs"),
        "{-# LANGUAGE CPP #-}\nmodule Main where\nmain :: IO ()\n#ifdef linux_HOST_OS\nmain = print (1 :: Int)\n#else\nmain = 'not linux'\n#endif\n",
    )
    .unwrap();
    let run = |target: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
            .current_dir(&dir)
            .args(["M.hs", "--target", target, "--emit", "mcor", "-o", "o.mcor"])
            .output()
            .unwrap()
            .status
            .success()
    };
    let results = [
        "x86_64-unknown-linux-gnu",
        "aarch64-apple-darwin",
        "wasm32-wasip1",
    ]
    .map(run);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(results, [true, false, false]);
}

/// `StrictData` puts `!` before every field of a `data` declaration (I3).
#[test]
fn adr0183_i3_strict_data_is_a_bang_on_every_field() {
    let source = |bang: &str| {
        format!(
            "module Main where\ndata P a = P {bang}Int {bang}a | Q {{ q :: {bang}[a] }} deriving (Eq, Show)\nnewtype N = N Int\nmain :: IO ()\nmain = print (P (length \"a\") (head \"b\"), Q (tail \"cd\"))\n"
        )
    };
    let compile = |src: &str, names: &[&str]| {
        let options = HaskellCompileOptions {
            extensions: vec![HaskellExtensionScope {
                path: None,
                names: names.iter().map(|n| (*n).to_owned()).collect(),
            }],
            ..HaskellCompileOptions::default()
        };
        compile_program_with_options(&[SourceText::utf8("A.hs", src)], &options)
            .unwrap()
            .core
            .to_binary_bytes()
    };
    let banged = compile(&source("!"), &[]);
    assert_eq!(compile(&source(""), &["StrictData"]), banged);
    assert_ne!(compile(&source(""), &[]), banged);
}
