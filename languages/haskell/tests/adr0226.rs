//! Root ADR 0226: export lists with qualified names. GHC 9.14.1 accepts and rejects the same
//! programs, and prints the same output.

use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, compile_program, compile_program_with_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

/// The modules that the cases import.
const SHARED: &str = r#"
@M
module M where

infixr 5 <+>

f :: Int -> Int
f x = x + 1

(<+>) :: Int -> Int -> Int
a <+> b = a * 10 + b

data T = C | D { fld :: Int } deriving Show

newtype N = N { unN :: Int }

type Syn = Int

class Pretty a where
  pretty :: a -> String

instance Pretty Bool where
  pretty b = if b then "yes" else "no"
@M2
module M2 where

f :: Int -> Int
f x = x + 2

data T = C | E deriving Show

type Syn = Int
@M3
module M3 where

fld :: Int -> Int
fld x = x + 3

data V = V Int
@P1
{-# LANGUAGE PatternSynonyms #-}
module P1 where

data T = C | D Int deriving Show

data K1 = K1

class K a where
  k :: a -> Int

type S = T

pattern P :: Int -> T
pattern P n = D n

pattern Q :: Int -> Int -> (Int, Int)
pattern Q { pa, pb } = (pa, pb)

pattern R :: Int -> T
pattern R { rf } = D rf

pattern Any :: a
pattern Any <- _

pattern B :: Bool
pattern B = True
@F
{-# LANGUAGE DuplicateRecordFields #-}
module F (A(..), B(..)) where

data A = A { x :: Int }
data B = B { x :: Int }
"#;

/// Parts `@Name` of `text`, as files `Name.hs`.
fn files(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('@') {
            out.push((format!("{name}.hs"), String::new()));
        } else if let Some((_, src)) = out.last_mut() {
            src.push_str(line);
            src.push('\n');
        }
    }
    out
}

/// The files of a case, with the shared modules that they import. The last
/// file of the case comes first: it is the entry and gives the interface.
fn sources(case: &str) -> Vec<SourceText> {
    let own = files(case);
    let mut all: Vec<(String, String)> = files(SHARED)
        .into_iter()
        .filter(|(path, _)| {
            let module = path.trim_end_matches(".hs");
            own.iter().any(|(_, src)| {
                src.lines()
                    .any(|l| l.starts_with("import") && l.split([' ', '(']).any(|w| w == module))
            })
        })
        .chain(own.clone())
        .collect();
    all.rotate_right(1);
    all.into_iter()
        .map(|(path, src)| SourceText::utf8(path, src))
        .collect()
}

fn assert_output(case: &str, expected: &str) {
    let mods = compile_program(&sources(case)).expect("compile Haskell");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// Each case is `== <error>` and its files.
fn assert_errors(cases: &str) {
    for case in cases.split("\n== ").skip(1) {
        let (expected, case) = case.split_once('\n').expect("an error and files");
        let err = compile_program(&sources(case)).err().unwrap_or_default();
        assert!(
            err.contains(expected),
            "expected {expected:?}, got {err:?} for\n{case}"
        );
    }
}

/// Each case is the module `R` and a line that uses it.
fn assert_accepted(cases: &str) {
    for case in cases.split("\n== ").skip(1) {
        let (_, case) = case.split_once('\n').expect("a name and files");
        if let Err(e) = compile_program(&sources(case)) {
            panic!("{e} for\n{case}");
        }
    }
}

const QUALIFIED: &str = r#"
@R1
module R1 (X.f) where
import qualified M as X
@U1
module U1 where
import R1
out :: [Int]
out = [f 1, R1.f 2]
@R2
module R2 ((M.<+>), M.pretty) where
import qualified M
@U2
module U2 where
import R2
out :: (Int, Int, String)
out = (1 <+> 2 <+> 3, 4 R2.<+> 5, pretty True)
@R3
module R3 (M.T, M.Syn) where
import qualified M
@U3
module U3 where
import R3
g :: Maybe T -> Syn
g _ = 2
out :: R3.Syn
out = g Nothing
@R4
module R4 (M.T(..), M.N(..)) where
import qualified M
@U4
module U4 where
import R4
out :: (T, Int, Bool)
out = (D { fld = 3 }, unN (N 4), case C of { C -> True; D _ -> False })
@R5
module R5 (M.T(M.C, D), M.fld) where
import qualified M
@U5
module U5 where
import R5
out :: ([T], Int)
out = ([C, R5.D 1], fld (D 5))
@R6
module R6 (M.T(M.D, M.fld)) where
import M
@U6
module U6 where
import R6
out :: Int
out = fld (D 6)
@R7
module R7 (M.Pretty(..)) where
import qualified M
@U7
module U7 where
import R7
instance Pretty Int where
  pretty n = show (n + 1)
out :: String
out = pretty (6 :: Int) ++ R7.pretty False
@R8
module R8 (M.Pretty(pretty)) where
import qualified M
@U8
module U8 where
import R8
instance R8.Pretty Char where
  pretty c = [c, c]
out :: String
out = pretty 'x'
@R10
module R10 (R10.f, R10.V(..), (R10.<->)) where
infixl 6 <->
f :: Int -> Int
f x = x * 2
data V = V Int deriving Show
(<->) :: Int -> Int -> Int
a <-> b = a - b
@R11
module R11 (R10.f) where
import qualified R10
@U11
module U11 where
import R10 (V(..), (<->))
import R11
out :: (Int, V, Int)
out = (f 7, V 8, 9 <-> 1 <-> 2)
@R12
module R12 (M.f) where
import qualified M
f :: Int
f = 0
@R13
module R13 (M.f, X.f, M.Syn, X.Syn) where
import qualified M
import qualified M as X
@R14
module R14 (module M, M.f) where
import M
@R15
module R15 (M3.V) where
import qualified M3
@U15
module U15 where
import R12
import qualified R13
import qualified R14
import R15
v :: Maybe V -> R13.Syn
v _ = 0
out :: [Int]
out = [f 1, R13.f 2, R14.f 3, R14.fld (R14.D 4), v Nothing]
@Main
module Main where
import qualified U1
import qualified U2
import qualified U3
import qualified U4
import qualified U5
import qualified U6
import qualified U7
import qualified U8
import qualified U11
import qualified U15
main :: IO ()
main = do
  print U1.out
  print U2.out
  print U3.out
  print U4.out
  print U5.out
  print U6.out
  putStrLn U7.out
  putStrLn U8.out
  print U11.out
  print U15.out
"#;

const QUALIFIED_OUTPUT: &str = r#"[2,3]
(33,45,"yes")
2
(D {fld = 3},4,True)
([C,D {fld = 1}],5)
6
7no
xx
(14,V 8,6)
[2,3,4,4,0]
"#;

#[test]
fn adr0226_i1_qualified_exports_are_visible_unqualified() {
    assert_output(QUALIFIED, QUALIFIED_OUTPUT);
}

const SUBORDINATE: &str = r#"
@R1
module R1 (T(..)) where
import M (T)
import qualified M as X
@R2
module R2 (T(..), g) where
import M (T(..))
import qualified M
fld :: Int -> Int
fld x = x - 1
g :: Int
g = R2.fld 1
@R3
module R3 (M.T(..)) where
import qualified M
import M3 (fld)
@R4
{-# LANGUAGE PatternSynonyms #-}
module R4 (T(.., P), K1(K1)) where
import P1
@R5
{-# LANGUAGE PatternSynonyms #-}
module R5 (P1.T(P, .., R, rf, Any)) where
import qualified P1
@R6
module R6 (T(..)) where
import R5
@U1
module U1 where
import R1
out :: [T]
out = [C, D 1]
@U2
module U2 where
import R2
out :: (Int, Int)
out = (fld (D 2), g)
@U3
module U3 where
import R3
out :: Int
out = fld (D 3)
@U4
module U4 where
import R4 (T(..))
out :: (T, Int)
out = (P 4, case D 5 of { P n -> n; _ -> 0 })
@U6
module U6 where
import R6 (T(..))
h :: T -> Int
h (P 0) = 0
h (R n) = n
h Any = -1
out :: ([Int], Int, T)
out = (map h [D 0, D 6, C], rf (D 7), C)
@Main
module Main where
import qualified U1
import qualified U2
import qualified U3
import qualified U4
import qualified U6
main :: IO ()
main = do
  print U1.out
  print U2.out
  print U3.out
  print U4.out
  print U6.out
"#;

const SUBORDINATE_OUTPUT: &str = r#"[C,D {fld = 1}]
(2,0)
3
(D 4,5)
([0,6,-1],7,C)
"#;

const SUBORDINATE_ERRORS: &str = r#"
== unknown constructor 'C'
@R
module R (M.T) where
import qualified M
@Main
module Main where
import R
main :: IO ()
main = print C
== unknown constructor 'C'
@R
module R (M.T(..)) where
import qualified M (T)
@Main
module Main where
import R
main :: IO ()
main = print C
== unknown constructor 'P'
@R
{-# LANGUAGE PatternSynonyms #-}
module R (T(..)) where
data T = C | D Int
pattern P :: Int -> T
pattern P n = D n
@Main
module Main where
import R
main :: IO ()
main = case P 1 of { _ -> print 'a' }
== exported name 'M.T(M2.C)' is not in scope
@R
module R (M.T(M2.C)) where
import qualified M
import qualified M2
@Main
module Main where
import R
main :: IO ()
main = print 'a'
"#;

#[test]
fn adr0226_i2_subordinate_names_belong_to_the_type() {
    assert_output(SUBORDINATE, SUBORDINATE_OUTPUT);
    assert_errors(SUBORDINATE_ERRORS);
}

const EXPORT_ERRORS: &str = r#"
== exported name 'M.C' is not in scope
@Main
module Main (main, M.C) where
import qualified M
main :: IO ()
main = print 'a'
== exported name 'M.nope' is not in scope
@Main
module Main (main, M.nope) where
import qualified M
main :: IO ()
main = print 'a'
== exported name 'M.T(Nope)' is not in scope
@Main
module Main (main, M.T(Nope)) where
import qualified M
main :: IO ()
main = print 'a'
== exported name 'T(fld)' is not in scope
@Main
module Main (main, T(D, fld)) where
import M (T(D))
main :: IO ()
main = print 'a'
== exported name 'Pretty(f)' is not in scope
@Main
module Main (main, Pretty(f)) where
import M
main :: IO ()
main = print 'a'
== pattern synonym 'B' cannot be exported with 'T'
@Main
module Main (main, T(B)) where
import P1
main :: IO ()
main = print 'a'
== pattern synonym 'pa' cannot be exported with 'T'
@Main
module Main (main, T(pa)) where
import P1
main :: IO ()
main = print 'a'
== pattern synonym 'P' cannot be exported with 'K'
@Main
module Main (main, K(.., P)) where
import P1
main :: IO ()
main = print 'a'
== pattern synonym 'P' cannot be exported with 'S'
@Main
module Main (main, S(P)) where
import P1
main :: IO ()
main = print 'a'
== conflicting exports for 'f'
@Main
module Main (main, M.f, M2.f) where
import qualified M
import qualified M2
main :: IO ()
main = print 'a'
== conflicting exports for 'T'
@Main
module Main (main, M.T, M2.T) where
import qualified M
import qualified M2
main :: IO ()
main = print 'a'
== conflicting exports for 'Syn'
@Main
module Main (main, M.Syn, M2.Syn) where
import qualified M
import qualified M2
main :: IO ()
main = print 'a'
== conflicting exports for 'C'
@Main
module Main (main, module M, module M2) where
import M (T(C))
import M2 (T(C))
main :: IO ()
main = print 'a'
== conflicting exports for 'f'
@Main
module Main (main, module M, module M2) where
import M (f)
import M2 (f)
main :: IO ()
main = print 'a'
== ambiguous exported name 'Z.f'
@Main
module Main (main, Z.f) where
import qualified M as Z
import qualified M2 as Z
main :: IO ()
main = print 'a'
== ambiguous exported name 'Main.f'
@Main
module Main (main, Main.f) where
import qualified M as Main
f :: Int
f = 0
main :: IO ()
main = print 'a'
"#;

#[test]
fn adr0226_i3_invalid_export_lists_are_errors() {
    assert_errors(EXPORT_ERRORS);
}

fn interface(case: &str) -> HaskellCompileOutput {
    compile_program_with_options(&sources(case), &HaskellCompileOptions::default())
        .expect("compile Haskell")
}

#[test]
fn adr0226_i4_interface_names_have_no_qualifier() {
    let out = interface(
        "@R\nmodule R (X.f, (X.<+>), X.T(..), X.fld, R.g) where\nimport qualified M as X\ng :: Int\ng = 1\n",
    );
    let names: Vec<(&str, &str)> = out
        .interface
        .exports
        .iter()
        .map(|e| (e.name.as_str(), e.core_symbol.as_str()))
        .collect();
    assert_eq!(names.len(), 4, "{names:?}");
    for (name, symbol) in [("f", "M__f"), ("fld", "M__fld"), ("g", "R__g")] {
        assert!(names.contains(&(name, symbol)), "{name}: {names:?}");
    }
    assert!(
        names
            .iter()
            .any(|(n, s)| *n == "<+>" && s.starts_with("M__"))
    );
    let ctors = |out: &HaskellCompileOutput| -> Vec<(String, String, Vec<String>)> {
        out.interface
            .data_types
            .iter()
            .map(|d| {
                let ctors = d.constructors.iter().map(|c| c.name.clone()).collect();
                (d.name.clone(), d.qualified_name.clone(), ctors)
            })
            .collect()
    };
    let expected = |name: &str, qual: &str, ctors: &[&str]| {
        let ctors = ctors.iter().map(|c| (*c).to_owned()).collect();
        (name.to_owned(), qual.to_owned(), ctors)
    };
    assert_eq!(ctors(&out), [expected("T", "M.T", &["C", "D"])]);

    let xy = "@X\nmodule X (T) where\ndata T = A Int | C Int\n@Y\nmodule Y (U(..)) where\ndata U = N | A Bool Int\n";
    for (list, imports) in [
        ("T, U(..)", "import X\nimport Y"),
        ("X.T, Y.U(..)", "import X\nimport Y"),
        ("X.T, Y.U(..)", "import qualified X\nimport qualified Y"),
    ] {
        let out = interface(&format!("{xy}@R\nmodule R ({list}) where\n{imports}\n"));
        assert_eq!(
            ctors(&out),
            [expected("T", "X.T", &[]), expected("U", "Y.U", &["N", "A"])],
            "{list} with {imports}"
        );
    }
}

const OWN: &str = r#"
@Main
module Main (main) where
import qualified M

data T = C Int | D { fld :: Main.Syn } deriving Show

type Syn = Int

class Size a where
  size :: a -> Int

instance Main.Size Main.T where
  size (Main.C n) = n
  size Main.D { fld = n } = n * 2

total :: Main.Size a => [a] -> Int
total [] = 0
total (x : xs) = size x + Main.total xs

sizes xs = case xs of
  [] -> []
  y : ys -> Main.size y : Main.sizes ys

f :: Int -> Int
f x = x * 3

main :: IO ()
main = do
  print (Main.f 2, M.f 2, let f = 5 in Main.f f)
  print (Main.total [Main.C 1, Main.D { Main.fld = 4 }], Main.sizes [Main.C 7])
  print (map Main.fld [Main.D 8], (Main.C 9) :: Main.T)
"#;

const OWN_ERRORS: &str = r#"
== ambiguous name 'Main.f'
@Main
module Main where
import qualified M as Main
f :: Int
f = 0
main :: IO ()
main = print Main.f
== ambiguous constructor 'Main.C'
@Main
module Main where
import qualified M as Main
data V = C
main :: IO ()
main = case Main.C of { _ -> print 'a' }
== ambiguous type 'Main.T'
@Main
module Main where
import qualified M as Main
data T = V
g :: Main.T -> Int
g _ = 1
main :: IO ()
main = print 'a'
"#;

#[test]
fn adr0226_i5_own_module_name_qualifies_own_definitions() {
    assert_output(OWN, "(6,3,15)\n(9,[7])\n([8],C 9)\n");
    assert_errors(OWN_ERRORS);
}

const UNCHANGED: &str = r#"
@Empty
module Empty () where
g :: Int
g = 1
@Again
{-# LANGUAGE DuplicateRecordFields #-}
module Again (A(..), B(..)) where
import F
@Main
{-# LANGUAGE DuplicateRecordFields #-}
module Main where
import Again
import Empty
import M
g :: String
g = "own"
b :: B
b = B { x = 2 }
a :: A
a = A { x = 1 }
sum2 :: A -> B -> Int
sum2 A { x = n } B { x = m } = n + m
main :: IO ()
main = print (g, sum2 a b, f 1)
"#;

const UNCHANGED_ACCEPTED: &str = r#"
== fields listed by name
@R
{-# LANGUAGE DuplicateRecordFields #-}
module R (A(A, x), B(B, x)) where
data A = A { x :: Int }
data B = B { x :: Int }
@Main
module Main where
import R
main :: IO ()
main = print 'a'
== a type twice
@R
module R (T(..), T, module M) where
import M
@Main
module Main where
import R
main :: IO ()
main = print [C, D 1]
== a field beside a function
@R
module R (M.T(..), M3.fld) where
import qualified M
import qualified M3
@Main
module Main where
import R (T(C))
main :: IO ()
main = print C
"#;

const UNCHANGED_ERRORS: &str = r#"
== unknown function 'f'
@R
module R (module M) where
import qualified M
@Main
module Main where
import R
main :: IO ()
main = print (f 1)
"#;

#[test]
fn adr0226_i6_unqualified_and_module_exports_are_unchanged() {
    assert_output(UNCHANGED, "(\"own\",3,2)\n");
    assert_accepted(UNCHANGED_ACCEPTED);
    assert_errors(UNCHANGED_ERRORS);
}

/// `P`, `Q` and `C` name both a pattern synonym and a type or a class.
const TYPE_AND_PATTERN: &str = r#"
@B
{-# LANGUAGE PatternSynonyms #-}
module B (V (.., Q), P, B.Q, C, pattern R) where

data V = V Int deriving Show

type P = Int

pattern P :: Int -> V
pattern P x = V x

data Q = MkQ

pattern Q :: V
pattern Q = V 7

class C a where
  c :: a -> Int
  c _ = 5

instance C Int

pattern C :: V
pattern C = V 8

type R = Bool

pattern R :: Int -> V
pattern R x = V x
@Main
module Main where
import B

data R = Own deriving Show

p :: V -> P
p (R n) = n

q :: Maybe Q -> V
q Nothing = Q
q (Just _) = V 0

k :: C a => a -> String
k _ = "C"

main :: IO ()
main = print ((p (V 3), q Nothing), (k (1 :: Int), Own))
"#;

#[test]
fn adr0226_i1_a_plain_name_exports_the_type_and_not_the_pattern_synonym() {
    assert_output(TYPE_AND_PATTERN, "((3,V 7),(\"C\",Own))\n");
}

/// GHC 9.10.3 rejects these too: a plain name is a type or a class (GHC-76037), and the pattern
/// synonym of the same name is not visible to the importer.
const PATTERNS_AS_PLAIN_NAMES: &str = r#"
== exported name 'P' is not in scope
@Main
{-# LANGUAGE PatternSynonyms #-}
module Main (main, P) where
pattern P :: Int
pattern P = 1
main :: IO ()
main = print 'a'
== unknown constructor 'P'
@B
{-# LANGUAGE PatternSynonyms #-}
module B (P) where
type P = Int
pattern P :: Int
pattern P = 1
@Main
module Main where
import B
main :: IO ()
main = print (P :: Int)
"#;

#[test]
fn adr0226_i3_a_plain_name_does_not_export_a_pattern_synonym() {
    assert_errors(PATTERNS_AS_PLAIN_NAMES);
}
