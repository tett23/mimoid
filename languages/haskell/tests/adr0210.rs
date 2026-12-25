//! ADR 0210: functional dependencies and default signatures.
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

/// The expected values were those of `3bb5e29c`, before functional dependencies. ADR 0197 changed
/// them: a list comprehension calls `listConcatMap` instead of `concatMap`. ADR 0196 moved `print`
/// from the Prelude to `GHC.Internal.IO`, so the test puts its former name back. Root ADR 0281
/// changed them with the spelling of symbols, and ADR 0199 with the arity of
/// `Data.Map.fromListWith`.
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
    let text = format!("{own:?}").replace("GHC__Internal__IO__print", "Prelude__print");
    assert_eq!((own.len(), fnv1a64(&text)), (16, 3_771_487_753_111_424_531));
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
        (
            "ds type differs",
            "2:45: default signature of 'p' does not match the type of the method",
        ),
        (
            "ds without body",
            "2:1: default signature of 'p' has no default definition",
        ),
        (
            "ds no method",
            "2:27: 'q' is not a method of class 'Main.P'",
        ),
        ("ds twice", "2:45: duplicate default signature for 'p'"),
        (
            "ds instance lacks constraint",
            "4:10: no instance for 'Show T' (needed by the default definition of 'p')",
        ),
    ] {
        let error = try_compile(program(name)).err().unwrap_or_default();
        let start = format!("Main.hs:{start}");
        assert!(error.starts_with(&start), "{name}\n{start}\n{error}");
    }
}

#[test]
fn adr0210_i1_default_signature_programs_match_ghc() {
    ghc_programs::check(PROGRAMS, "ds ");
}

#[test]
fn adr0210_i6_default_bodies_are_checked_at_the_class() {
    let class = "module Main (main) where
class P a where
  p :: a -> String
  default p :: Show a => a -> String
  p x = if x == x then show x else \"\"
";
    let main = "main :: IO ()\nmain = pure ()\n";
    let errors = ["", "instance P Int\n", "instance P Int where p _ = \"\"\n"].map(|instance| {
        try_compile(&format!("{class}{instance}{main}"))
            .err()
            .unwrap_or_default()
    });
    assert!(errors[0].starts_with("Main.hs:5:"), "{}", errors[0]);
    assert!(errors[0].contains("could not deduce 'Eq"), "{}", errors[0]);
    assert_eq!(errors[1], errors[0]);
    assert_eq!(errors[2], errors[0]);
}

#[test]
fn adr0210_i8_empty_instance_equals_written_body() {
    let class = "{-# LANGUAGE DefaultSignatures #-}
module Main (main) where
class P a where
  p :: Ord b => b -> a -> b -> String
  default p :: (Show a, Q a, Eq b) => b -> a -> b -> String
  p x a y = show a ++ q a ++ (if x == y then \"=\" else \"/\")
class Q a where { q :: a -> String; q _ = \"q\" }
data T a = T a | U [T a] deriving Show
instance Q (T a) where { q (T _) = \"t\"; q (U ts) = concatMap q ts }
";
    let main = "
use :: P a => a -> String
use a = p 'x' a 'y' ++ p (1 :: Int) a 1
main :: IO ()
main = putStrLn (use (U [T 'a', U []])) >> putStrLn (p True (T ()) True)
";
    for instance in [
        "instance Show a => P (T a)",
        "instance Show a => P (T a) where p x a y = show a ++ q a ++ (if x == y then \"=\" else \"/\")",
    ] {
        assert_prints(
            &format!("{class}{instance}{main}"),
            "U [T 'a',U []]t/U [T 'a',U []]t=\nT ()t=\n",
        );
    }
}

/// The bytes that `instance Binary T` writes are those of GHC.
#[test]
fn adr0210_binary_empty_instance_matches_ghc() {
    ghc_programs::check(include_str!("fixtures/adr0210/binary.txt"), "binary ");
}

/// Only a program that loads `GHC.Generics` too loads `Data.Binary.Generic`.
#[test]
fn adr0210_i9_generic_binary_is_loaded_on_demand() {
    let core = |import: &str| {
        let source =
            format!("import Data.Binary\n{import}main :: IO ()\nmain = print (encode 'a')\n");
        format!("{:?}", compile(&source).core)
    };
    let class = "_Dict_Data.Binary.Generic.SumSize";
    assert!(!core("").contains(class));
    assert!(core("import GHC.Generics\n").contains(class));
}

/// `default m :: ...` has no meaning outside a class.
#[test]
fn adr0210_i1_default_signatures_belong_in_a_class() {
    for (src, place) in [
        (
            "f :: Int\nf = 1\ndefault f :: Int\nmain = print f\n",
            "Main.hs:3:1: ",
        ),
        (
            "data T = T\ninstance Show T where { default show :: T -> String; show _ = \"\" }\nmain = print T\n",
            "Main.hs:2:25: ",
        ),
    ] {
        let error = try_compile(src).err().unwrap_or_default();
        assert!(
            error.starts_with(place) && error.contains("belongs in a class declaration"),
            "{error}"
        );
    }
}

/// The variables of a quantified type stay as they are: a dependency can use them to decide
/// other types, but it cannot decide them (ADR 0183).
#[test]
fn adr0210_i1_quantified_variables_are_not_improved() {
    let head = "{-# LANGUAGE FunctionalDependencies, UndecidableInstances #-}
module Main (main) where
class D a b | a -> b where { d :: a -> b -> String }
instance D Int Bool where { d _ b = show b }
instance D [a] a where { d xs _ = show (length xs) }
";
    for (decls, place) in [
        (
            "f :: (forall b. b -> String) -> String
f g = g True
main :: IO ()
main = putStrLn (f (\\x -> d (1 :: Int) x))
",
            "9:27",
        ),
        // The type of `r` is outside the quantified type.
        (
            "f :: (forall a. a -> b) -> b
f g = g True
main :: IO ()
main = let k r = f (\\x -> if null (d [x] r) then r else r) in print (length (show (k True)))
",
            "9:36",
        ),
    ] {
        let error = try_compile(&format!("{head}{decls}"))
            .err()
            .unwrap_or_default();
        assert!(
            error.starts_with(&format!("Main.hs:{place}: type mismatch"))
                && error.contains("functional dependency 'a -> b'"),
            "{error}"
        );
    }
    assert_prints(
        &format!(
            "{head}{}",
            "newtype T = T { unT :: forall b. D Int b => b -> String }
f :: (forall a b. (D a b, Show b) => a -> [b] -> String) -> String
f g = g (1 :: Int) [True]
h :: (D a b, Show b) => a -> [b] -> String
h a bs = concatMap (d a) bs ++ show bs
p :: (forall a. a -> a -> String) -> String
p g = g (1 :: Int) 2 ++ g True False
main :: IO ()
main = do
  putStrLn (f h)
  putStrLn (unT (T (d (2 :: Int))) True)
  putStrLn (p (\\x y -> d [x] y))
"
        ),
        "True[True]\nTrue\n11\n",
    );
}

#[test]
fn adr0210_i8_default_signatures_can_take_quantified_arguments() {
    let class = |t: &str| {
        format!(
            "{{-# LANGUAGE DefaultSignatures #-}}
module Main (main) where
class C a where
  m :: (forall x. Show x => x -> a) -> a
  default m :: Show a => (forall y. Show y => {t}) -> a
  m k = k (show (k True))
instance C [Char]
main :: IO ()
main = putStrLn (m show)
"
        )
    };
    assert_prints(&class("y -> a"), "\"\\\"True\\\"\"\n");
    let error = try_compile(&class("a -> y")).err().unwrap_or_default();
    assert!(
        error.starts_with("Main.hs:5:11: default signature of 'm' does not match"),
        "{error}"
    );
}

/// A default body has the variables of the `forall` of its default signature, and not those of
/// the type of the method (ADR 0183).
#[test]
fn adr0210_i1_default_bodies_have_the_variables_of_their_signature() {
    let source = |method: &str, default: &str| {
        format!(
            "{{-# LANGUAGE DefaultSignatures #-}}
module Main (main) where
class C f where
  m :: {method}
  default m :: {default}
  m _ xs = map (length . h) xs
    where
      h :: a -> [a]
      h x = x : xs
newtype W s = W s deriving Show
instance C W
main :: IO ()
main = print (m (W 'x') \"ab\")
"
        )
    };
    let method = "f s -> [a] -> [Int]";
    let context = "Show (f Int) =>";
    let quantified = |t: &str| format!("forall s a. {t}");
    let own = quantified(&format!("{context} {method}"));
    assert_prints(&source(method, &own), "[3,3]\n");
    let error = try_compile(&source(&quantified(method), &format!("{context} {method}")))
        .err()
        .unwrap_or_default();
    assert!(error.starts_with("Main.hs: type mismatch"), "{error}");
}
