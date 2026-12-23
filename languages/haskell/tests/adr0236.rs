//! ADR 0236: the names in an import list are looked up by kind, and a name that the module
//! does not export is an error at the import.
//!
//! The programs are accepted and rejected as in GHC 9.10.3.

use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;

const M: &str = r#"module M (f, T(..), U(A), V, C(..), D(d1), (<+>), Syn, N(MkN, unN)) where
f :: Int -> Int
h :: Int -> Int
f = (+ 1)
h = f
data T = T1 | T2 { fld :: Int } deriving Show
data U = A | B
data V = V deriving Show
class C a where { m1 :: a -> Int; m1 _ = 1; m2 :: a -> Int; m2 _ = 2 }
class D a where { d1 :: a -> Int; d1 _ = 1; d2 :: a -> Int; d2 _ = 2 }
instance C Int
infixl 6 <+>
(<+>) :: Int -> Int -> Int
(<+>) = (+)
type Syn = Int
newtype N = MkN { unN :: Int }
"#;

/// A type and a constructor with the same name.
const M4: &str = "module M4 where\ndata K = K | L\n";

/// A constructor operator.
const M5: &str = "module M5 where\ninfixr 5 :+\ndata E = Int :+ Int | O\n";

/// A pattern synonym.
const M6: &str = "{-# LANGUAGE PatternSynonyms #-}\nmodule M6 (pattern P, E(..)) where\npattern P :: Int -> Maybe Int\npattern P x = Just x\ndata E = E | F\n";

const REEXPORT: &str = "module R (module M) where\nimport M (f, T(..))\n";

const SUB2: &str = "module A where\nimport Data.List (sort, nub2)\na :: Int\na = 1\n";

/// The modules that a program can import. `R` imports `M`.
const MODULES: &[(&str, &str)] = &[
    ("M", M),
    ("M4", M4),
    ("M5", M5),
    ("M6", M6),
    ("R", REEXPORT),
    ("A", SUB2),
];

fn compile(main: &str) -> Result<(), String> {
    let imports = |name: &str| {
        main.lines().any(|line| {
            let mut words = line.split([' ', '(']).filter(|w| *w != "qualified");
            words.next() == Some("import") && words.next() == Some(name)
        })
    };
    let sources: Vec<SourceText> = std::iter::once(("Main", main))
        .chain(
            MODULES
                .iter()
                .copied()
                .filter(|(name, _)| imports(name) || (*name == "M" && imports("R"))),
        )
        .map(|(name, code)| SourceText::utf8(format!("{name}.hs"), code))
        .collect();
    compile_program_with_options(&sources, &HaskellCompileOptions::default()).map(|_| ())
}

/// `import_line`, with a `main` that does not use what it imports.
fn unused(import_line: &str) -> String {
    format!("module Main where\n{import_line}\nmain :: IO ()\nmain = print (1 :: Int)\n")
}

fn unused_pattern(import_line: &str) -> String {
    format!(
        "{{-# LANGUAGE PatternSynonyms #-}}\n{}",
        unused(import_line)
    )
}

/// The lines `imports`, with a `main` that uses the expressions `uses`.
fn using(imports: &[&str], uses: &[&str]) -> String {
    let body: String = uses
        .iter()
        .map(|e| format!("  case {e} of {{ _ -> print (1 :: Int) }}\n"))
        .collect();
    format!(
        "module Main where\n{}\nmain :: IO ()\nmain = do\n{body}",
        imports.join("\n")
    )
}

fn assert_error(program: &str, expected: &str) {
    let e = compile(program).expect_err(program);
    assert!(
        e.contains(expected),
        "expected `{expected}`, got `{e}`\n{program}"
    );
}

fn assert_ok(program: &str) {
    if let Err(e) = compile(program) {
        panic!("should compile: {e}\n{program}");
    }
}

#[test]
fn adr0236_i1_unknown_import_names_are_errors() {
    for (import, name) in [
        ("import M (nope)", "nope"),
        ("import M (Nope)", "Nope"),
        ("import M ((<->))", "<->"),
        ("import M (h)", "h"),
        ("import M (f, h)", "h"),
        ("import qualified M as X (nope)", "nope"),
        ("import M (T(Nope))", "T(Nope)"),
        ("import M (T(T1, nope))", "T(nope)"),
        ("import M (U(B))", "U(B)"),
        ("import M (V(V))", "V(V)"),
        ("import M (C(m1, nope))", "C(nope)"),
        ("import M (D(d2))", "D(d2)"),
        ("import M (Syn(A))", "Syn(A)"),
        ("import M (U(T1))", "U(T1)"),
    ] {
        assert_error(
            &unused(import),
            &format!("module 'M' does not export '{name}' (imported by 'Main')"),
        );
    }
    for name in ["Nope", "T1"] {
        assert_error(
            &unused(&format!("import M (type {name})")),
            &format!("module 'M' does not export '{name}' (imported by 'Main')"),
        );
    }
    assert_error(
        &unused("import M (T1)"),
        "'T1' is a constructor of 'T' in module 'M'; import it as 'T(T1)' (imported by 'Main')",
    );
    for name in ["Nope", "U"] {
        assert_error(
            &unused_pattern(&format!("import M (pattern {name})")),
            &format!("module 'M' does not export pattern '{name}' (imported by 'Main')"),
        );
    }
    for import in ["import M6 (P)", "import qualified M6 as X (E, P)"] {
        assert_error(
            &unused(import),
            "'P' is a pattern synonym in module 'M6'; import it as 'pattern P' (imported by 'Main')",
        );
    }
    assert_error(
        &unused("import R (V)"),
        "module 'R' does not export 'V' (imported by 'Main')",
    );
}

#[test]
fn adr0236_i2_error_names_the_module_and_marks_library_modules() {
    assert_error(
        &unused("import Data.List (nosuchname)"),
        "module 'Data.List' does not export 'nosuchname' (imported by 'Main'; mimoid may not have it yet)",
    );
    assert_error(
        &unused("import Prelude (Maybe(Nope))"),
        "module 'Prelude' does not export 'Maybe(Nope)' (imported by 'Main'; mimoid may not have it yet)",
    );
    assert_error(
        &unused("import A (a)"),
        "module 'Data.List' does not export 'nub2' (imported by 'A'; mimoid may not have it yet)",
    );
    // `adr0236_i1_unknown_import_names_are_errors` checks the whole text for other modules.
}

#[test]
fn adr0236_i3_type_items_do_not_import_constructors() {
    for import in ["import M4 (K)", "import M4 (K())"] {
        assert_error(&using(&[import], &["K"]), "unknown constructor 'K'");
    }
    assert_ok(&using(
        &["import qualified M4 as X (K(..))", "import M4 (K(K))"],
        &["X.K", "X.L", "K"],
    ));
}

#[test]
fn adr0236_i4_unknown_hidden_names_are_ignored() {
    assert_ok(&using(
        &[
            "import qualified M as A1 hiding (nope)",
            "import qualified M as A2 hiding (T(Nope))",
            "import qualified M as A3 hiding (T1)",
            "import qualified Data.List as A4 hiding (nosuchname)",
            // A name in the parentheses is hidden only if the module exports it with that type.
            "import qualified M as A5 hiding (U(T1))",
            "import qualified M as A6 hiding (Nope(T1))",
            "import qualified M as A7 hiding (T(f))",
        ],
        &[
            "A1.f 1",
            "A2.f 1",
            "A3.f 1",
            "A4.sort [2, 1 :: Int]",
            "A5.T1",
            "A6.T1",
            "A7.f 1",
        ],
    ));
}

#[test]
fn adr0236_i5_pattern_items_import_constructors_and_synonyms() {
    let pragma = "{-# LANGUAGE PatternSynonyms #-}\n";
    assert_ok(&format!(
        "{pragma}{}",
        using(
            &[
                "import M (pattern T1)",
                "import M6 (pattern P, pattern E)",
                "import qualified M6 as X (pattern P)",
                "import qualified M6 as Y hiding (P)",
                "type E = Int",
            ],
            &[
                "T1",
                "P 1",
                "(case Just 2 of { P n -> n; _ -> 0 })",
                "X.P 1",
                "E",
                "(1 :: E)",
                "Y.F",
            ],
        )
    ));
    for import in ["import M6 hiding (P)", "import M6 hiding (pattern P)"] {
        assert_error(
            &format!("{pragma}{}", using(&[import], &["P 1"])),
            "unknown constructor 'P'",
        );
    }
}

#[test]
fn adr0236_i5_valid_import_lists_are_unchanged() {
    for import in ["import M4 hiding (K)", "import M4 hiding (K(..))"] {
        assert_error(&using(&[import], &["K"]), "unknown constructor 'K'");
    }
    assert_ok(&using(
        &[
            "import qualified M4 as A1 hiding (K())",
            "import qualified M4 as A2 hiding (K(L))",
            "import M ()",
            "import qualified M as A3 (T())",
            "import qualified M as A4 (U(..))",
            "import qualified M as A5 (V(..))",
            "import qualified M as A6 (Syn(..))",
            "import M (f, f)",
            "import qualified M as A7 (fld, T(T2))",
            "import qualified M as A8 (m1)",
            "import M ((<+>))",
            "import qualified M as A9 (N(MkN, unN))",
            "import qualified M as B1 (type Syn, type T)",
            "import qualified M4 as B2 hiding (type K)",
            "import qualified M5 as B3 (E ((:+)))",
            "import qualified M5 as B4 (E (..))",
        ],
        &[
            "A1.K",
            "A2.K",
            "A4.A",
            "(1 :: A6.Syn)",
            "f 1",
            "A7.fld (A7.T2 1)",
            "A8.m1 (1 :: Int)",
            "1 <+> 2",
            "A9.unN (A9.MkN 1)",
            "(1 :: B1.Syn)",
            "B2.K",
            "1 B3.:+ 2",
            "1 B4.:+ 2",
        ],
    ));
    assert_ok(&format!(
        "{{-# LANGUAGE CPP #-}}\n{}",
        using(
            &[
                "#if 0",
                "import Data.List (nosuch)",
                "#endif",
                "import M (f",
                "#if 0",
                "  , nosuch",
                "#endif",
                "  )",
            ],
            &["f 1"]
        )
    ));
}

/// GHC 9.10.3 exports these names from these modules too, and the library defines them in
/// another module.
#[test]
fn adr0236_i5_library_modules_reexport_what_the_library_has() {
    assert_ok(&using(
        &[
            "import Control.Applicative (Applicative (liftA2, pure), asum)",
            "import qualified Control.Applicative as Ap (Applicative (..))",
            "import Control.Exception (ioError)",
            "import Control.Monad ((=<<), (<$), sequence, sequence_)",
            "import Control.Monad.ST (RealWorld, ST)",
            "import qualified Data.ByteString as BS (empty, fromStrict, tail, toStrict)",
            "import qualified Data.ByteString.Char8 as BC (breakSubstring, isPrefixOf, pack, splitAt)",
            "import qualified Data.ByteString.Internal as BI (empty)",
            "import Data.Char (Char, ord)",
            "import qualified Data.Foldable as F (asum, find, forM_, mapM_, sequence_)",
            "import qualified Data.List as L ((!!), (++), all, and, any, concat, concatMap, drop, elem, filter, foldl, foldr, head, init, iterate, last, length, lines, map, maximum, minimum, notElem, null, or, product, repeat, replicate, reverse, scanl, scanl1, scanr, scanr1, sum, tail, take, unlines, unwords, words, zip, zip3, zipWith)",
            "import qualified Data.Map as M (filter, foldlWithKey, fromList, fromListWith, fromSet, keysSet, mapWithKey)",
            "import qualified Data.Map.Strict as MS (foldlWithKey, notMember, size)",
            "import Data.Maybe (Maybe (..), fromMaybe)",
            "import Data.Semigroup (Semigroup (stimes, (<>)))",
            "import qualified Data.Semigroup as S (Semigroup (..))",
            "import qualified Data.String as Str (String, lines, unlines, unwords, words)",
            "import qualified Data.Text.Internal as T (append, pack)",
            "import qualified Data.Traversable as T (mapAccumL)",
            "import GHC.Exts (Bool (..), Constraint, Double, Down (..), Float, Ordering (..), coerce, seq)",
            "import GHC.IO (FilePath, catch, evaluate, throwIO, unsafePerformIO)",
            "import qualified GHC.Int as I (Int)",
            "import qualified GHC.Word as W (Word)",
            "import System.IO (FilePath, TextEncoding, utf8)",
        ],
        &[
            "fromMaybe 1 (Just (2 :: Int))",
            "asum [Nothing, Just 'a']",
            "liftA2 (+) (Just 1) (Just (2 :: Int))",
            "Ap.liftA2 (+) (Just 1) (Just (2 :: Int))",
            "stimes (2 :: Int) \"a\"",
            "S.stimes (2 :: Int) \"a\"",
            "BS.tail (BC.pack \"ab\")",
            "BS.toStrict (BS.fromStrict BI.empty)",
            "L.filter even (L.map (+ 1) [1, 2 :: Int])",
            "M.foldlWithKey (\\n k v -> n + k + v) 0 (M.fromList [(1, 2 :: Int)])",
            "F.find even [1, 2 :: Int]",
            "T.append (T.pack \"a\") (T.pack \"b\")",
            "(1 :: I.Int, 1 :: W.Word)",
        ],
    ));
}
