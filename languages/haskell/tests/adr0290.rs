//! Root ADR 0290: an error names the file it is in, once, in every stage of the compiler.

use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use std::path::PathBuf;
use std::process::Command;

const MAIN: &str = "module Main where\nimport A\nimport B\nmain :: IO ()\nmain = print (a + b)\n";
const A: &str = "module A where\na :: Int\na = 1\n";

/// A text of `B.hs`, and the start of its error.
const CASES: &[(&str, &str)] = &[
    // Reading.
    ("module B where\nb = (1\n", "B.hs: syntax error"),
    (
        "{-# LANGUAGE NoSuchExtension #-}\nmodule B where\nb = 1 :: Int\n",
        "B.hs:1: Unsupported extension",
    ),
    (
        "module B where\ndata D a = D a deriving Generic1\nb = 1 :: Int\n",
        "B.hs: deriving Generic1 is not supported (ADR 0221)",
    ),
    // The order of the modules.
    (
        "module B where\nimport Zz\nb = 1 :: Int\n",
        "B.hs: unknown module 'Zz'",
    ),
    (
        "module A where\nb = 1 :: Int\n",
        "B.hs: module 'A' is given twice",
    ),
    // Type inference.
    (
        "module B where\nimport A (z)\nb = 1 :: Int\n",
        "B.hs: module 'A' does not export 'z'",
    ),
    (
        "module B where\nb :: Int\nb = c\n",
        "B.hs: unknown function 'c'",
    ),
    ("module B where\nb :: Int\nb = 'x'\n", "B.hs: type mismatch"),
    (
        "module B where\nb :: Int\nb = length (show id)\n",
        "B.hs:3:13: no instance for",
    ),
    // Lowering.
    (
        "{-# LANGUAGE MagicHash #-}\nmodule B where\nb :: Int\nb = 1\nf = \"\\300\"#\n",
        "B.hs: primitive string literal must",
    ),
    (
        "{-# LANGUAGE MagicHash #-}\nmodule B where\nimport GHC.Exts\nb :: Int\nb = 1\nf x = tagToEnum# x\n",
        "B.hs:6:7: the result type of 'tagToEnum#'",
    ),
];

fn compile(files: &[(&str, &str)]) -> String {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(path, text)| SourceText::utf8(*path, *text))
        .collect();
    compile_program_with_options(&sources, &HaskellCompileOptions::default())
        .err()
        .unwrap_or_default()
}

/// The first line that `mimoid-hs` writes for `files`, without the directory.
fn run_cli(name: &str, files: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!("adr0290-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let paths: Vec<PathBuf> = files
        .iter()
        .map(|(path, text)| {
            std::fs::write(dir.join(path), text).unwrap();
            dir.join(path)
        })
        .collect();
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .args(&paths)
        .args(["--emit", "mcor", "-o"])
        .arg(dir.join("out.mcor"))
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let text = String::from_utf8(out.stderr).unwrap();
    let prefix = format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR);
    text.lines()
        .next()
        .unwrap_or_default()
        .replacen(&prefix, "", 1)
}

#[test]
fn adr0290_i1_every_stage_names_the_file() {
    for (i, (b, start)) in CASES.iter().enumerate() {
        let files = [("Main.hs", MAIN), ("A.hs", A), ("B.hs", b)];
        let error = compile(&files);
        assert!(error.starts_with(start), "{start}\n{error}");
        let line = run_cli(&i.to_string(), &files);
        assert!(line.starts_with(&format!("haskell: {start}")), "{line}");
    }
    // The file is that of the module in the message.
    let cycle = compile(&[
        ("Main.hs", MAIN),
        ("A.hs", A),
        ("B.hs", "module B where\nimport Main\nb = 1 :: Int\n"),
    ]);
    assert!(
        cycle.starts_with("Main.hs: import cycle through module 'Main'"),
        "{cycle}"
    );
    let one = compile(&[("x/M.hs", "main = print c\n")]);
    assert!(one.starts_with("x/M.hs: unknown function 'c'"), "{one}");
}

#[test]
fn adr0290_i2_the_file_is_named_once() {
    for (b, _) in CASES {
        let error = compile(&[("Main.hs", MAIN), ("A.hs", A), ("B.hs", b)]);
        assert_eq!(error.matches("B.hs").count(), 1, "{error}");
        assert!(!error.contains("A.hs"), "{error}");
    }
}

#[test]
fn adr0290_i3_places_are_in_the_named_file() {
    let b = |head: &str, body: &str| format!("{head}module B where\n{body}\nb :: Int\nb = 1\n");
    let long = format!("module A where\n{}a :: Int\na = 1\n", "\n".repeat(40));
    for (text, start) in [
        (b("", "f = show id"), "x/B.hs:2:5: no instance for"),
        (b("\n\n", "f = show id"), "x/B.hs:4:5: no instance for"),
        (
            b("", "data T = T (Int -> Int)\n  deriving Show"),
            "x/B.hs:3:12: no instance for",
        ),
        (
            b(
                "{-# LANGUAGE CPP, MagicHash #-}\n#if 1\n#endif\n",
                "g = 'c'#; f = show id",
            ),
            "x/B.hs:5:15: no instance for",
        ),
    ] {
        // The two files have the same name in different directories.
        let main = MAIN.replace("module Main", "module Main (main)");
        let error = compile(&[("Main.hs", &main), ("y/B.hs", &long), ("x/B.hs", &text)]);
        assert!(error.starts_with(start), "{start}\n{error}");
    }
}
