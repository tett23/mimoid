//! ADR 0210: functional dependencies.
//!
//! The expected output and the places of errors are those of GHC 9.10.3.

use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, HaskellDictError, compile_program_with_options,
};
use mimoid_hs::types::{Pred, Ty, list, tapp, tcon};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, fnv1a64};
use std::time::{Duration, Instant};

mod ghc_programs;

const PROGRAMS: &str = include_str!("fixtures/adr0210/programs.txt");

fn try_compile(src: &str) -> Result<HaskellCompileOutput, String> {
    let source = SourceText::utf8("Main.hs", src);
    compile_program_with_options(&[source], &HaskellCompileOptions::default())
}

fn compile(src: &str) -> HaskellCompileOutput {
    try_compile(src).unwrap_or_else(|e| panic!("{e}\n{src}"))
}

fn assert_prints(src: &str, expected: &str) {
    assert_e2e_wasm_and_native(std::slice::from_ref(&compile(src).core), expected);
}

/// The source of the program `name` of the fixtures.
fn program(name: &str) -> &'static str {
    let (_, rest) = PROGRAMS
        .split_once(&format!("\n=== {name}\n"))
        .unwrap_or_else(|| panic!("no program '{name}'"));
    let (source, _) = rest.split_once("\n--- ").expect("a program has a result");
    source
}

/// `decls` in every order.
fn orders<'a>(decls: &[&'a str]) -> Vec<Vec<&'a str>> {
    match decls {
        [] => vec![Vec::new()],
        _ => (0..decls.len())
            .flat_map(|i| {
                let mut rest = decls.to_vec();
                let first = rest.remove(i);
                orders(&rest).into_iter().map(move |mut o| {
                    o.insert(0, first);
                    o
                })
            })
            .collect(),
    }
}

#[test]
fn adr0210_i1_fundep_programs_match_ghc() {
    ghc_programs::check(PROGRAMS, "fd ");
}

const HEADER: &str = "{-# LANGUAGE FunctionalDependencies, UndecidableInstances #-}\nmodule Main (main) where\nclass C a b | a -> b where op :: a -> b\n";

#[test]
fn adr0210_i2_instance_order_does_not_matter() {
    // The dictionaries are the same, so the names of the instances tell the choice.
    let programs: &[(&[&str], &str, &str)] = &[
        (
            &[
                "instance C Int Bool where op = (> 0)",
                "instance C a b => C [a] [b] where op = map op",
                "instance {-# OVERLAPPING #-} C [Char] [Int] where op _ = [7]",
            ],
            "main :: IO ()\nmain = print (op [[1 :: Int], [0]]) >> print (op \"x\")\n",
            "[[True],[False]]\n[7]\n",
        ),
        // One instance matches, and another one only on the left of the dependency.
        (
            &[
                "instance C a b => C (Maybe a) b where op = maybe undefined op",
                "instance {-# OVERLAPPING #-} C (Maybe Int) Bool where op _ = True",
                "instance C Int Bool where op = (> 0)",
            ],
            "main :: IO ()\nmain = print (op (Just (0 :: Int)) :: Bool)\n",
            "True\n",
        ),
    ];
    for (instances, rest, expected) in programs {
        for order in orders(instances) {
            assert_prints(&format!("{HEADER}{}\n{rest}", order.join("\n")), expected);
        }
    }
    // Of two instances that disagree, no order takes one.
    let instances = ["import I ()", "import J ()"];
    for order in orders(&instances) {
        let main = format!(
            "{}\nimport K\nmain = print (op (1 :: Int))\n",
            order.join("\n")
        );
        let files = [
            ("Main.hs", main.as_str()),
            (
                "K.hs",
                "{-# LANGUAGE FunctionalDependencies #-}\nmodule K where\nclass C a b | a -> b where op :: a -> b\n",
            ),
            (
                "I.hs",
                "module I where\nimport K\ninstance C Int Bool where op = (> 0)\n",
            ),
            (
                "J.hs",
                "module J where\nimport K\ninstance C Int Char where op _ = 'j'\n",
            ),
        ];
        let sources = files.map(|(name, text)| SourceText::utf8(name, text));
        let error = compile_program_with_options(&sources, &HaskellCompileOptions::default())
            .err()
            .unwrap_or_default();
        assert!(
            error.contains("4:15: type mismatch: ") && error.contains("'a -> b' of class 'K.C'"),
            "{error}"
        );
    }
}

#[test]
fn adr0210_i3_annotations_do_not_change_results() {
    let instances =
        "instance C Int Bool where op = (> 0)\ninstance C a b => C [a] [b] where op = map op\n";
    for (without, with) in [
        ("op [[1 :: Int]]", "(op [[1 :: Int]] :: [[Bool]])"),
        (
            "let f x = op [x] in (f (1 :: Int), f [2 :: Int])",
            "let { f :: C a b => a -> [b]; f x = op [x] } in (f (1 :: Int), f [2 :: Int])",
        ),
        (
            "let x = op (3 :: Int) in [x, x]",
            "let { x :: Bool; x = op (3 :: Int) } in [x, x]",
        ),
    ] {
        let outputs = [without, with].map(|e| {
            let src = format!("{HEADER}{instances}main :: IO ()\nmain = print ({e})\n");
            let out =
                mimoid_lang_common::harness::run_wasm_and_native(&[compile(&src).core], false);
            assert_eq!(out.0, out.1);
            String::from_utf8_lossy(&out.0).into_owned()
        });
        assert_eq!(outputs[0], outputs[1], "{without}");
    }
}

#[test]
fn adr0210_i5_improvement_terminates() {
    let start = Instant::now();
    let error = try_compile(program("fd improvement does not end"))
        .err()
        .unwrap_or_default();
    assert!(error.contains("goes deeper than 200"), "{error}");
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_prints(program("fd nested 190 deep"), "1\n");
}

#[test]
fn adr0210_i7_resolve_matches_inference() {
    let out = compile(&format!(
        r"{HEADER}
instance C Int Bool where op = (> 0)
instance C a b => C [a] [b] where op = map op
class S a where s :: a -> String
instance (Show c, C a c) => S [a] where s = concatMap (show . op)
class C a b => E a b
instance E Int Bool
class Z a where z :: a -> String
instance (Show c, E a c) => Z (Maybe a) where z = maybe undefined (show . op)
main :: IO ()
main = putStrLn (s [[1 :: Int]]) >> putStrLn (z (Just (0 :: Int)))
"
    ));
    assert_e2e_wasm_and_native(std::slice::from_ref(&out.core), "[True]\nFalse\n");
    let (int, bool) = (tcon("Prelude.Int"), tcon("Prelude.Bool"));
    // The dictionary of the context, as in the calls of `main`.
    let show = |t: &Ty| {
        out.interface
            .resolve_instance("Prelude.Show", std::slice::from_ref(t))
            .expect("Show")
    };
    let c = |a: &Ty, b: &Ty| {
        out.interface
            .resolve_instance("Main.C", &[a.clone(), b.clone()])
            .expect("C")
    };
    let (ints, bools) = (list(int.clone()), list(bool.clone()));
    let s = out
        .interface
        .resolve_instance("Main.S", &[list(ints.clone())])
        .expect("S");
    assert_eq!(s.args, [show(&bools), c(&ints, &bools)]);
    let maybe = |t: &Ty| tapp(tcon("Prelude.Maybe"), t.clone());
    let z = out
        .interface
        .resolve_instance("Main.Z", &[maybe(&int)])
        .expect("Z");
    assert_eq!(z.args[0], show(&bool));
    assert_eq!(z.args[1].args, []);
    // No dependency decides the type for `Bool`.
    assert!(matches!(
        out.interface.resolve_instance("Main.Z", &[maybe(&bool)]),
        Err(HaskellDictError::NoInstance(Pred { .. }))
    ));
}

/// The equality gives the type family its result, which the dependency needs.
#[test]
fn adr0210_i7_resolve_uses_equalities_and_dependencies() {
    let source = format!(
        r"{{-# LANGUAGE TypeFamilies #-}}
{HEADER}
type family F a
type instance F Int = Char
instance C Char Bool where op = (== 'x')
class Z a where z :: a -> String
instance (F a ~ b, C b c, Show c) => Z (Maybe a) where z _ = []
main :: IO ()
main = pure ()
"
    );
    let options = HaskellCompileOptions {
        keep_all_instances: true,
        ..HaskellCompileOptions::default()
    };
    let out = compile_program_with_options(&[SourceText::utf8("Main.hs", &source)], &options)
        .unwrap_or_else(|e| panic!("{e}"));
    let resolve = |class: &str, args: &[Ty]| out.interface.resolve_instance(class, args);
    let (int, char, bool) = (
        tcon("Prelude.Int"),
        tcon("Prelude.Char"),
        tcon("Prelude.Bool"),
    );
    let maybe = |t: &Ty| tapp(tcon("Prelude.Maybe"), t.clone());
    let z = resolve("Main.Z", &[maybe(&int)]).expect("Z");
    let c = resolve("Main.C", &[char, bool.clone()]).expect("C");
    let show = resolve("Prelude.Show", std::slice::from_ref(&bool)).expect("Show");
    assert_eq!(z.args, [c, show]);
    // The family has no result for `Bool`.
    assert!(resolve("Main.Z", &[maybe(&bool)]).is_err());
}

/// The expected values are those of `3bb5e29c`, before functional dependencies.
#[test]
fn adr0210_i4_other_programs_are_unchanged() {
    let out = compile(
        r"module Main (main) where
import qualified Data.Map as M
class Conv a b where conv :: a -> b
instance Conv Int Bool where conv = (> 0)
instance Conv a b => Conv [a] [b] where conv = map conv
class Show a => Named a where
  name :: a -> String
  name = show
instance Named Int
instance (Named a, Named b) => Named (a, b) where name (a, b) = name a ++ name b
both x y = (conv x, name y)
main :: IO ()
main = do
  let twice x = (conv [x], conv [x])
      n = 3
  print (twice (1 :: Int) :: ([Bool], [Bool]))
  print (both [1 :: Int] (2 :: Int, 3 :: Int) :: ([Bool], String))
  print (M.toList (M.fromListWith (+) [(even k, n * k) | k <- [1 .. 5 :: Integer]]))
",
    );
    // The functions of the program, without those of the base library.
    let own: Vec<_> = out
        .core
        .funcs
        .iter()
        .filter(|f| f.name.starts_with("Main__"))
        .collect();
    assert_eq!(
        (own.len(), fnv1a64(&format!("{own:?}"))),
        (16, 13_513_974_795_755_329_252)
    );
}

#[test]
fn adr0210_i1_errors_name_the_place() {
    for (name, start) in [
        (
            "fd conflict",
            "3:10: functional dependency 'a -> b' of class 'Main.C' conflicts between instances: Main.C Int Bool, Main.C Int Char",
        ),
        (
            "fd conflict overlapping",
            "3:31: functional dependency 'a -> b' of class 'Main.C' conflicts between instances: Main.C [a] Bool, Main.C [Int] Char",
        ),
        (
            "fd coverage fails",
            "3:10: instance 'Main.C [a] b' does not determine 'b' (functional dependency 'a -> b')",
        ),
        (
            "fd liberal coverage without undecidable",
            "4:10: instance 'Main.C [a] [b]' does not determine 'b' (functional dependency 'a -> b'); the context does, with 'UndecidableInstances'",
        ),
        (
            "fd unknown variable",
            "2:15: type variable 'c' is not a parameter of class 'Main.E'",
        ),
        (
            "fd type error message",
            "4:15: type mismatch: Bool vs Int (functional dependency 'a -> b' of class 'Main.C')",
        ),
        ("fd absent is ambiguous", "3:8: ambiguous type variable"),
        (
            "fd signature ambiguous other way",
            "3:6: ambiguous type variable",
        ),
        (
            "fd context variable undetermined",
            "4:10: ambiguous type variable",
        ),
        (
            "fd class variable not fixed by method",
            "3:19: ambiguous type variable",
        ),
        ("fd defaulting", "4:8: ambiguous type variable"),
        ("fd improvement does not end", "4:8: solving "),
    ] {
        let error = try_compile(program(name)).err().unwrap_or_default();
        assert!(error.starts_with(start), "{name}\n{start}\n{error}");
    }
}
