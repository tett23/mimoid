//! ADR 0183: the syntax and the meaning of the GHC extensions that golem and peg-hs use.

mod ghc_programs;

use mimoid::TargetTriple;
use mimoid_hs::extensions::{HaskellExtensionScope, prepare_source_for};
use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;

/// Compares the programs whose names start with `prefix` with GHC.
fn check(prefix: &str) {
    ghc_programs::check(include_str!("adr0183/programs.txt"), prefix);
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
fn adr0183_i5_derived_functor_foldable_traversable() {
    check("i5 ");
}

#[test]
fn adr0183_i6_type_application_order() {
    check("i6 ");
}

#[test]
fn adr0183_i6_scoped_variables_in_annotations() {
    check("i6s ");
}

#[test]
fn adr0183_i11_equality_constraints() {
    check("i11 ");
}

#[test]
fn adr0183_i7_quantified_arguments_and_fields() {
    check("i7 ");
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

/// Kinds, type operators, and strings, numbers and constructors in types.
#[test]
fn adr0183_a2_type_level_literals() {
    check("a2 types");
}

#[test]
fn adr0183_a2_overloaded_lists() {
    check("a2 lists");
}

#[test]
fn adr0183_i12_static_is_a_name_without_the_extension() {
    check("i12 ");
}

#[test]
fn adr0183_a2_static_pointers() {
    check("a2 static");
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
