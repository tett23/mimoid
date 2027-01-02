//! ADR 0189: extensions given from outside a source, and extensions mimoid does not support.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::extensions::{
    ALIASES, EDITIONS, EXTENSIONS, ExtensionSupport, HaskellExtensionScope, prepare_source,
};
use mimoid_hs::program::{
    BASE_LIBRARY, HaskellCompileOptions, HaskellSubsetPolicy, compile_program_with_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::run_wasm_and_native;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn scope(path: Option<&str>, names: &[&str]) -> HaskellExtensionScope {
    HaskellExtensionScope {
        path: path.map(PathBuf::from),
        names: names.iter().map(|n| (*n).to_owned()).collect(),
    }
}

fn options(
    extensions: Vec<HaskellExtensionScope>,
    defines: &[(&str, &str)],
) -> HaskellCompileOptions {
    HaskellCompileOptions {
        extensions,
        cpp_defines: defines
            .iter()
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
            .collect(),
        ..HaskellCompileOptions::default()
    }
}

fn compile(
    path: &str,
    src: &str,
    options: &HaskellCompileOptions,
) -> Result<FrontendCoreModule, String> {
    compile_program_with_options(&[SourceText::utf8(path, src)], options).map(|out| out.core)
}

fn error(src: &str, options: &HaskellCompileOptions) -> String {
    compile("M.hs", src, options).expect_err("the source should be an error")
}

fn output(src: &str, options: &HaskellCompileOptions) -> String {
    let core = compile("M.hs", src, options).expect("the source should compile");
    let (wasm, native) = run_wasm_and_native(&[core], false);
    assert_eq!(wasm, native);
    String::from_utf8(wasm).expect("UTF-8 output")
}

/// Whether an extension is on in a source, without compiling it.
fn is_on(path: &str, src: &str, scopes: &[HaskellExtensionScope], name: &str) -> bool {
    prepare_source(&SourceText::utf8(path, src), scopes, &[])
        .expect("the extensions should be accepted")
        .extensions
        .is_on(name)
}

const TEXT_MAIN: &str = "module Main where
import qualified Data.Text as T
main :: IO ()
main = print (T.length \"abc\")
";

const CPP_MAIN: &str = "module Main where
#if 1
main :: IO ()
main = print (1 :: Int)
#endif
";

const LAZY_FIELD_MAIN: &str = "module Main where
data P = P ~Int Int
main :: IO ()
main = case P 1 2 of P a b -> print (a + b)
";

const AMBIGUOUS_MAIN: &str = "module Main where
f :: Show a => Int
f = 3
main :: IO ()
main = print 1
";

const OVERLOADED_VALUE_MAIN: &str = "module Main where
n = 3
main :: IO ()
main = print (n :: Int, n :: Double)
";

/// The instance is only allowed with `UndecidableInstances` (ADR 0210).
const LIBERAL_MAIN: &str = "module Main where
class C a b | a -> b where c :: a -> b
instance C Int Bool where c = (> 0)
instance C a b => C [a] [b] where c = map c
main :: IO ()
main = print (c [1 :: Int])
";

const LOCAL_MAIN: &str = "module Main where
f :: Int -> (Int, Int)
f k = (g 1, g 2) where g x = x + k
main :: IO ()
main = print (f 3)
";

const STAR_MAIN: &str = "module Main where
type a * b = (a, b)
f :: Int * Bool -> Int
f (n, _) = n
main :: IO ()
main = print (f (1, True))
";

const SET_MAIN: &str = "module Main where
import Data.Set (Set)
main :: IO ()
main = print ([2, 1] :: Set Int)
";

const STATIC_MAIN: &str = "module Main where
import GHC.StaticPtr
main :: IO ()
main = print (deRefStaticPtr (static 1) :: Int)
";

const DERIVE_ANY_CLASS_MAIN: &str = "module Main where
class C a where
  m :: a -> String
  m _ = \"ok\"
data T = T deriving C
main :: IO ()
main = putStrLn (m T)
";

fn semantic() -> Vec<&'static str> {
    EXTENSIONS
        .iter()
        .filter(|e| e.support == ExtensionSupport::Semantic)
        .map(|e| e.name)
        .collect()
}

#[test]
fn adr0189_i1_flag_api_and_pragma_agree() {
    let cases = [
        ("OverloadedStrings", TEXT_MAIN),
        ("CPP", CPP_MAIN),
        ("Strict", LAZY_FIELD_MAIN),
        ("StrictData", LAZY_FIELD_MAIN),
        ("AllowAmbiguousTypes", AMBIGUOUS_MAIN),
        ("NoMonomorphismRestriction", OVERLOADED_VALUE_MAIN),
        ("MonoLocalBinds", LOCAL_MAIN),
        ("NoStarIsType", STAR_MAIN),
        ("UndecidableInstances", LIBERAL_MAIN),
        ("OverloadedLists", SET_MAIN),
        ("StaticPointers", STATIC_MAIN),
        ("DeriveAnyClass", DERIVE_ANY_CLASS_MAIN),
    ];
    assert_eq!(
        semantic().into_iter().collect::<BTreeSet<_>>(),
        cases
            .iter()
            .map(|(n, _)| n.strip_prefix("No").unwrap_or(n))
            .collect(),
        "every extension that changes the meaning of a source needs a case"
    );
    for (name, src) in cases {
        // `MonoLocalBinds` only takes programs away.
        assert_eq!(
            compile("M.hs", src, &HaskellCompileOptions::default()).is_err(),
            name != "MonoLocalBinds",
            "{name}"
        );
        // The pragma goes on the first line, so that the lines stay the same.
        let by_pragma = compile(
            "M.hs",
            &format!("{{-# LANGUAGE {name} #-}} {src}"),
            &HaskellCompileOptions::default(),
        )
        .unwrap();
        let by_option = compile("M.hs", src, &options(vec![scope(None, &[name])], &[])).unwrap();
        assert_eq!(
            by_pragma.to_binary_bytes(),
            by_option.to_binary_bytes(),
            "{name}"
        );

        let dir =
            std::env::temp_dir().join(format!("mimoid-adr0189-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("M.hs"), src).unwrap();
        let run = |flags: &[&str]| {
            let status = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
                .current_dir(&dir)
                .args(flags)
                .args(["M.hs", "--emit", "mcor", "-o", "out.mcor"])
                .output()
                .unwrap();
            assert!(
                status.status.success(),
                "{}",
                String::from_utf8_lossy(&status.stderr)
            );
            std::fs::read(dir.join("out.mcor")).unwrap()
        };
        let flag = run(&[&format!("-X{name}")]);
        let scoped = run(&["-XNoCPP", "--extensions-for", &format!("./M.hs={name}")]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(flag, by_option.to_binary_bytes(), "{name}");
        assert_eq!(flag, scoped, "{name}");
    }
}

/// The instance of `IsString` for `String` is visible whatever the module imports, as in GHC.
#[test]
fn adr0189_i1_string_literals_need_no_import() {
    let lib = "module Greeting where\n\ngreeting :: String\ngreeting = \"hello\"\n";
    let main = "module Main where\nimport Greeting\nmain :: IO ()\nmain = putStrLn greeting\n";
    let sources = [
        SourceText::utf8("Main.hs", main),
        SourceText::utf8("Greeting.hs", lib),
    ];
    let given = options(vec![scope(None, &["OverloadedStrings"])], &[]);
    let core = compile_program_with_options(&sources, &given)
        .expect("a String literal should compile")
        .core;
    let (wasm, native) = run_wasm_and_native(&[core], false);
    assert_eq!(wasm, b"hello\n");
    assert_eq!(native, b"hello\n");
}

#[test]
fn adr0189_i2_longest_path_wins() {
    let on = |path: &str, scopes: &[HaskellExtensionScope]| {
        let names: Vec<&str> = ["OverloadedStrings", "CPP", "LambdaCase"]
            .into_iter()
            .filter(|n| is_on(path, "main = x\n", scopes, n))
            .collect();
        names
    };
    let all = scope(None, &["OverloadedStrings"]);
    let src = scope(Some("a/src"), &["CPP"]);
    let sub = scope(Some("a/src/sub"), &["LambdaCase"]);
    assert_eq!(on("a/src/M.hs", &[all.clone(), src.clone()]), ["CPP"]);
    assert_eq!(on("./a/src/M.hs", &[src.clone(), all.clone()]), ["CPP"]);
    assert_eq!(on("a/src/sub/M.hs", &[src.clone(), sub]), ["LambdaCase"]);
    assert!(on("a/src2/M.hs", std::slice::from_ref(&src)).is_empty());
    assert_eq!(
        on("a/src2/M.hs", &[all.clone(), src.clone()]),
        ["OverloadedStrings"]
    );
    assert_eq!(
        on(
            "a/src/M.hs",
            &[scope(Some("a/src/M.hs"), &["LambdaCase"]), src.clone()]
        ),
        ["LambdaCase"]
    );
    assert!(on("a/src/M.hs", &[all.clone(), scope(Some("a/src"), &[])]).is_empty());

    let twice = [src, scope(Some("./a/src/"), &[])];
    let err = error("main = print 1\n", &options(twice.to_vec(), &[]));
    assert!(err.contains("given twice"), "{err}");
    let err = error("main = print 1\n", &options(vec![all.clone(), all], &[]));
    assert!(err.contains("given twice"), "{err}");
}

#[test]
fn adr0189_i3_last_setting_wins() {
    const NAMES: [&str; 2] = ["OverloadedStrings", "NoOverloadedStrings"];
    let mut lists: Vec<Vec<&str>> = vec![Vec::new()];
    for len in 1..=3usize {
        for bits in 0..1usize << len {
            lists.push((0..len).map(|i| NAMES[bits >> i & 1]).collect());
        }
    }
    for given in &lists {
        for pragmas in &lists {
            let src = if pragmas.is_empty() {
                "main = x\n".to_owned()
            } else {
                format!("{{-# LANGUAGE {} #-}}\nmain = x\n", pragmas.join(", "))
            };
            let last = given.iter().chain(pragmas).last();
            assert_eq!(
                is_on("M.hs", &src, &[scope(None, given)], "OverloadedStrings"),
                last == Some(&"OverloadedStrings"),
                "{given:?} then {pragmas:?}"
            );
        }
    }
    // The edition is decided before the other names, wherever it is written.
    let src = "{-# LANGUAGE NoLambdaCase, GHC2024 #-}\nmain = x\n";
    assert!(!is_on("M.hs", src, &[], "LambdaCase"));
    assert!(is_on(
        "M.hs",
        src,
        &[scope(None, &["Haskell2010"])],
        "DataKinds"
    ));
    assert!(!is_on(
        "M.hs",
        "main = x\n",
        &[scope(None, &["Haskell2010"])],
        "TupleSections"
    ));
    assert!(is_on("M.hs", "main = x\n", &[], "TupleSections"));
    // Implied extensions and aliases follow GHC.
    let on = |names: &[&str], name: &str| is_on("M.hs", "main = x\n", &[scope(None, names)], name);
    assert!(on(&["Haskell2010", "Rank2Types"], "ExplicitForAll"));
    assert!(!on(
        &["Haskell2010", "RankNTypes", "NoExplicitForAll"],
        "ExplicitForAll"
    ));
    assert!(on(
        &["Haskell2010", "ExplicitForAll", "NoRankNTypes"],
        "ExplicitForAll"
    ));
}

#[test]
fn adr0189_i4_unknown_name_is_an_error() {
    let main = "main :: IO ()\nmain = print 1\n";
    let none = HaskellCompileOptions::default();
    let err = error(
        &format!("\n{{-# LANGUAGE LambdaCase,\n  NoSuchExtension #-}}\n{main}"),
        &none,
    );
    assert_eq!(err, "M.hs:3: Unsupported extension: NoSuchExtension");
    let err = error(
        &format!("{{-# OPTIONS_GHC -Wall -XNoSuchExtension #-}}\n{main}"),
        &none,
    );
    assert_eq!(err, "M.hs:1: Unsupported extension: NoSuchExtension");
    let err = error(main, &options(vec![scope(None, &["NoSuchExtension"])], &[]));
    assert_eq!(
        err,
        "-XNoSuchExtension: Unsupported extension: NoSuchExtension"
    );
    // A name for a path that no source is under is still checked.
    let err = error(
        main,
        &options(vec![scope(Some("b"), &["overloadedStrings"])], &[]),
    );
    assert_eq!(
        err,
        "--extensions-for b=overloadedStrings: Unsupported extension: overloadedStrings"
    );
}

#[test]
fn adr0189_i5_table_covers_ghc_9_10_3() {
    let mut ghc: BTreeSet<String> = BTreeSet::new();
    let supported: BTreeSet<&str> = include_str!("adr0189/ghc-9.10.3-supported-extensions.txt")
        .lines()
        .collect();
    for name in &supported {
        if EDITIONS.iter().any(|(n, _)| n == name)
            || matches!(*name, "Safe" | "Trustworthy" | "Unsafe")
        {
            continue;
        }
        // A `No` form without its positive form is an extension of another platform.
        match name.strip_prefix("No") {
            Some(positive) if *name != "NondecreasingIndentation" => {
                ghc.insert(positive.to_owned());
            }
            _ => {
                ghc.insert((*name).to_owned());
            }
        }
    }
    let table: Vec<&str> = EXTENSIONS
        .iter()
        .map(|e| e.name)
        .chain(ALIASES.iter().map(|(alias, _)| *alias))
        .collect();
    let unique: BTreeSet<String> = table.iter().map(|n| (*n).to_owned()).collect();
    assert_eq!(unique.len(), table.len(), "a name is in the table twice");
    assert_eq!(unique, ghc);
    let known = |name: &str| EXTENSIONS.iter().any(|e| e.name == name);
    for (_, target) in ALIASES {
        assert!(known(target), "{target}");
    }
    for name in EXTENSIONS
        .iter()
        .flat_map(|e| e.implies.iter().map(|(n, _)| *n))
        .chain(EDITIONS.iter().flat_map(|(_, names)| names.iter().copied()))
    {
        assert!(known(name), "{name}");
    }
}

#[test]
fn adr0189_i6_unsupported_declarations_are_errors() {
    let main = "main :: IO ()\nmain = print 1\n";
    for e in EXTENSIONS
        .iter()
        .filter(|e| e.support == ExtensionSupport::RejectDeclaration)
    {
        let name = e.name;
        let expected = format!("extension {name} is not supported (ADR 0189)");
        let pragma = format!("{{-# LANGUAGE {name} #-}}\n{main}");
        assert_eq!(
            error(&pragma, &HaskellCompileOptions::default()),
            format!("M.hs:1: {expected}")
        );
        assert_eq!(
            error(main, &options(vec![scope(None, &[name])], &[])),
            format!("M.hs: -X{name}: {expected}")
        );
        assert!(!is_on(
            "M.hs",
            &format!("{{-# LANGUAGE No{name} #-}}\n{main}"),
            &[],
            name
        ));
    }
    let err = error(
        &format!("{{-# LANGUAGE NoFieldSelectors #-}}\n{main}"),
        &HaskellCompileOptions::default(),
    );
    assert_eq!(
        err,
        "M.hs:1: extension NoFieldSelectors is not supported (ADR 0189)"
    );
}

/// A program that uses the extension, in the syntax of GHC 9.10.3.
fn use_of(name: &str) -> Option<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/adr0189/uses");
    std::fs::read_to_string(dir.join(format!("{name}.hs"))).ok()
}

#[test]
fn adr0189_i7_unsupported_syntax_is_an_error() {
    let with = |names: &[&str]| options(vec![scope(None, names)], &[]);
    for syntax in [
        "$(f)",
        "$f",
        "$$(f)",
        "$$f",
        "[|1|]",
        "[||1||]",
        "[e|1|]",
        "[d|x = 1|]",
        "[t|Int|]",
        "[p|x|]",
    ] {
        let src = format!("main = print ()\n\nx = id {syntax}\n");
        assert_eq!(
            error(&src, &with(&["TemplateHaskell"])),
            "M.hs:3: TemplateHaskell syntax is not supported (ADR 0189)",
            "{syntax}"
        );
    }
    for syntax in ["[x|x <- xs]", "[x||y]", "[M.sql|a|]"] {
        let src = format!("main = print ()\nx = {syntax}\n");
        assert_eq!(
            error(&src, &with(&["QuasiQuotes"])),
            "M.hs:2: QuasiQuotes syntax is not supported (ADR 0189)",
            "{syntax}"
        );
    }

    // The same characters are ordinary Haskell where the extension gives them no meaning.
    let plain = "main :: IO ()
main = do
  let f = (+ 1)
      x = 2 :: Int
      xs = [1, 2, 3]
  print $(f x)
  print $x
  print [x|x <- xs]
";
    assert_eq!(
        output(plain, &HaskellCompileOptions::default()),
        "3\n2\n[1,2,3]\n"
    );
    let spaced = "{- $(a) [q|b|] -} -- $(c)
main :: IO ()
main = do
  let f = (+ 1)
      x = 2 :: Int
      x' = 3 :: Int
      g = f.f$x
  print $ (f x)
  print$x'
  print [ x | x <- [g] ]
  putStrLn \"$(d) [q|e|] \\\" $f\"
  print ['$', '\\'', '\"']
";
    assert_eq!(
        output(spaced, &with(&["TemplateHaskell", "QuasiQuotes"])),
        "3\n3\n[4]\n$(d) [q|e|] \" $f\n\"$'\\\"\"\n"
    );

    for e in EXTENSIONS
        .iter()
        .filter(|e| e.support == ExtensionSupport::RejectUse)
    {
        let src = use_of(e.name).unwrap_or_else(|| panic!("no program that uses {}", e.name));
        assert!(
            compile("Main.hs", &src, &HaskellCompileOptions::default()).is_err(),
            "{} is supported now: change its row in EXTENSIONS",
            e.name
        );
    }
    let hint = error(
        "{-# LANGUAGE Arrows #-}\nmain = proc x -> f -< x\n",
        &HaskellCompileOptions::default(),
    );
    assert!(hint.contains("note: these extensions are on"), "{hint}");
    assert!(hint.contains("Arrows"), "{hint}");
}

#[test]
fn adr0189_i8_defaults_are_unchanged() {
    let main = "module Main where\nmain :: IO ()\nmain = print (static 1)\n\nstatic :: Int -> Int\nstatic x = x + 1\n";
    let none = HaskellCompileOptions::default();
    assert_eq!(output(main, &none), "2\n");
    let plain = compile("M.hs", main, &none).unwrap().to_binary_bytes();
    let declared = |names: &str| {
        compile("M.hs", &format!("{{-# LANGUAGE {names} #-}} {main}"), &none)
            .unwrap()
            .to_binary_bytes()
    };
    assert_eq!(declared("GHC2021"), plain);
    assert_eq!(declared("NoRebindableSyntax, NoStrict"), plain);
    assert_eq!(declared("TemplateHaskell, QuasiQuotes, GADTs, Safe"), plain);
    // Every module of the base library passes the checks of its own pragmas.
    for (name, src) in BASE_LIBRARY {
        if let Err(e) = mimoid_hs::extensions::prepare_library(src, false) {
            panic!("{name}: {e}");
        }
    }
    let err = compile_program_with_options(
        &[SourceText::utf8("M.hs", main)],
        &HaskellCompileOptions {
            policy: HaskellSubsetPolicy::StrictHaskell2010,
            ..options(vec![scope(None, &["LambdaCase"])], &[])
        },
    )
    .unwrap_err();
    assert!(err.contains("StrictHaskell2010"), "{err}");
}

#[test]
fn adr0189_i9_cpp_defines() {
    let src = |cond: &str| {
        format!(
            "{{-# LANGUAGE CPP #-}}\nmodule Main where\nmain :: IO ()\n{cond}\nmain = putStrLn \"yes\"\n#else\nmain = putStrLn \"no\"\n#endif\n"
        )
    };
    let none = HaskellCompileOptions::default();
    let run = |cond: &str, defines: &[(&str, &str)]| output(&src(cond), &options(vec![], defines));
    assert_eq!(output(&src("#ifdef A"), &none), "no\n");
    assert_eq!(run("#ifdef A", &[("A", "1")]), "yes\n");
    assert_eq!(run("#if A == 2", &[("A", "2")]), "yes\n");
    assert_eq!(run("#if A == 2", &[("A", "2"), ("A", "3")]), "no\n");
    assert_eq!(
        run(
            "#if __GLASGOW_HASKELL__ == 1",
            &[("__GLASGOW_HASKELL__", "1")]
        ),
        "yes\n"
    );

    // As if every source with CPP began with the definition.
    let text = src("#if A == 2");
    let given = compile("M.hs", &text, &options(vec![], &[("A", "2")])).unwrap();
    let written = compile("M.hs", &format!("#define A 2\n{text}"), &none).unwrap();
    assert_eq!(given.to_binary_bytes(), written.to_binary_bytes());

    // Without CPP, the lines are not touched, so this one is a syntax error.
    let err = error(
        "main = print 1\n#ifdef A\n#endif\n",
        &options(vec![], &[("A", "1")]),
    );
    assert!(err.contains("syntax error"), "{err}");

    // The base library does not see the names: this one would break Data.Text.
    let text =
        "import qualified Data.Text as T\nmain :: IO ()\nmain = print (T.length (T.pack \"ab\"))\n";
    let plain = compile("M.hs", text, &none).unwrap();
    let defined = compile(
        "M.hs",
        text,
        &options(vec![], &[("where", "?"), ("Text", "?")]),
    )
    .unwrap();
    assert_eq!(plain.to_binary_bytes(), defined.to_binary_bytes());
}

#[test]
fn adr0189_a1_pragma_positions() {
    let on = |src: &str, name: &str| is_on("M.hs", src, &[], name);
    for src in [
        "{-# LANGUAGE LambdaCase,\n  OverloadedStrings #-}\nmain = x\n",
        "{- a\n {- b -}\n c -}\n{-# LANGUAGE OverloadedStrings #-}\nmain = x\n",
        "#!/usr/bin/env runghc\n-- c\n{-# language OverloadedStrings #-} module M where\n",
        "{-# OPTIONS_GHC -Wall -XOverloadedStrings #-}\nmain = x\n",
        "{-# LANGUAGE CPP #-}\n#define A 1\n#ifdef A\n{-# LANGUAGE OverloadedStrings #-}\n#endif\nmain = x\n",
        "{-# INLINE f #-}\n{-# LANGUAGE OverloadedStrings #-}\nmain = x\n",
    ] {
        assert!(on(src, "OverloadedStrings"), "{src}");
    }
    for src in [
        "module M where\n{-# LANGUAGE OverloadedStrings #-}\nmain = x\n",
        "import A\n{-# LANGUAGE OverloadedStrings #-}\nmain = x\n",
        "{- {-# LANGUAGE OverloadedStrings #-} -}\nmain = x\n",
        "-- {-# LANGUAGE OverloadedStrings #-}\nmain = x\n",
        "{-# LANGUAGE CPP #-}\n#ifdef A\n{-# LANGUAGE OverloadedStrings, NoSuchExtension #-}\n#endif\nmain = x\n",
        "{-# LANGUAGE NoOverloadedStrings #-}\nmain = x\n",
        "{-# LANGUAGE OverloadedStrings #-}\n{-# LANGUAGE NoOverloadedStrings #-}\nmain = x\n",
    ] {
        assert!(!on(src, "OverloadedStrings"), "{src}");
    }
    assert!(!on("main = \"{-# LANGUAGE CPP #-}\"\n", "CPP"));
}
