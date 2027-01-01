//! ADR 0180: classes are told apart by the module that declares them.
//!
//! The expected results are those of GHC 9.14.1.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, HaskellDictError, compile_program_with_options,
};
use mimoid_hs::types::{Pred, tcon};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, fnv1a64};
use std::collections::BTreeSet;

/// Modules that the programs below import, by name.
const MODULES: &[(&str, &str)] = &[
    (
        "M",
        r#"module M (Pretty(..), showM) where

class Pretty a where
  pretty :: a -> String

instance Pretty Int where
  pretty _ = "M-int"

showM :: Pretty a => a -> String
showM = pretty
"#,
    ),
    (
        "N",
        r#"module N (Pretty(..), showN) where

class Pretty a where
  size :: a -> Int
  pretty :: a -> String

instance Pretty Bool where
  size _ = 7
  pretty _ = "N-bool"

instance Pretty Int where
  size n = n
  pretty _ = "N-int"

showN :: Pretty a => a -> String
showN x = pretty x ++ show (size x)
"#,
    ),
    (
        "CM",
        r#"module CM (C(..), fM) where

class C a where
  name :: a -> String
  name _ = "M-default"

instance C Int

fM :: C a => a -> String
fM = name
"#,
    ),
    (
        "CN",
        r#"module CN (C(..), fN) where

class C a where
  name :: a -> String
  name _ = "N-default"

instance C Bool

fN :: C a => a -> String
fN = name
"#,
    ),
    (
        "BM",
        r#"module BM (Base(..)) where

class Base a where
  base :: a -> String

instance Base Int where
  base _ = "M-base"
"#,
    ),
    (
        "BN",
        r#"module BN (Sub(..)) where

class Base a where
  base :: a -> String

class Base a => Sub a where
  sub :: a -> String

instance Sub Int where
  sub = base
"#,
    ),
    (
        "A",
        r#"module A where

data T = T
"#,
    ),
    (
        "B",
        r#"module B where

class T a where
  t :: a -> Int
"#,
    ),
    (
        "R",
        r#"module R (Pretty(..), helper) where

import M

helper :: Int
helper = 1
"#,
    ),
    (
        "TA",
        r#"module TA where

data T = T
"#,
    ),
    (
        "TB",
        r#"module TB where

data T = T
"#,
    ),
    (
        "Q",
        r#"module Q where

class C_p a where
  f :: a -> String
  f _ = "plain"

instance C_p Int
"#,
    ),
];

fn try_compile(main: &str, modules: &[&str]) -> Result<HaskellCompileOutput, String> {
    try_compile_with(main, modules, &HaskellCompileOptions::default())
}

fn try_compile_with(
    main: &str,
    modules: &[&str],
    options: &HaskellCompileOptions,
) -> Result<HaskellCompileOutput, String> {
    let module = |name: &str| MODULES.iter().find(|m| m.0 == name).expect("a module").1;
    let sources: Vec<SourceText> = std::iter::once(("Main", main))
        .chain(modules.iter().map(|m| (*m, module(m))))
        .map(|(name, code)| SourceText::utf8(format!("{name}.hs"), code))
        .collect();
    compile_program_with_options(&sources, options)
}

fn compile(main: &str, modules: &[&str]) -> HaskellCompileOutput {
    try_compile(main, modules).unwrap_or_else(|e| panic!("should compile: {e}\n{main}"))
}

/// `compile` with `keep_all_instances` (ADR 0240).
fn compile_keeping_instances(main: &str, modules: &[&str]) -> HaskellCompileOutput {
    let options = HaskellCompileOptions {
        keep_all_instances: true,
        ..HaskellCompileOptions::default()
    };
    try_compile_with(main, modules, &options)
        .unwrap_or_else(|e| panic!("should compile: {e}\n{main}"))
}

/// A program: its main module, the other modules, and its output.
type Runs<'a> = &'a [(&'a str, &'a [&'a str], &'a str)];

fn check_runs(cases: Runs<'_>) {
    for (main, modules, expected) in cases {
        let core = compile(main, modules).core;
        assert_unique_symbols(&core);
        assert_e2e_wasm_and_native(&[core], expected);
    }
}

/// Like `Runs`, with a part of the error message.
fn check_errors(cases: Runs<'_>) {
    for (main, modules, expected) in cases {
        let e = try_compile(main, modules).expect_err(main);
        assert!(
            e.contains(expected),
            "expected `{expected}`, got `{e}`\n{main}"
        );
    }
}

fn assert_unique_symbols(core: &FrontendCoreModule) {
    let mut seen = BTreeSet::new();
    for f in &core.funcs {
        assert!(seen.insert(&f.name), "two functions are named {}", f.name);
    }
}

#[test]
fn adr0180_i1_same_named_classes_are_distinct() {
    check_errors(&[
        // instance of the other class
        (
            r#"module Main where

import M
import N ()

main :: IO ()
main = putStrLn (showM True)
"#,
            &["M", "N"],
            "no instance for 'M.Pretty Bool'",
        ),
        // superclass
        (
            r#"module Main where

import BM ()
import BN

main :: IO ()
main = putStrLn (sub (1 :: Int))
"#,
            &["BM", "BN"],
            "no instance for 'BN.Base Int'",
        ),
        // duplicate instance
        (
            r#"module Main where

import M

instance Pretty Int where
  pretty _ = "again"

main :: IO ()
main = putStrLn (showM (1 :: Int))
"#,
            &["M"],
            "duplicate instance 'M.Pretty Int'",
        ),
    ]);
    check_runs(&[
        // same type in both
        (
            r#"module Main where

import M (showM)
import N (showN)

main :: IO ()
main = putStrLn (showM (1 :: Int)) >> putStrLn (showN (1 :: Int))
"#,
            &["M", "N"],
            "M-int\nN-int1\n",
        ),
        // defaults
        (
            r#"module Main where

import CM (fM)
import CN (fN)

main :: IO ()
main = putStrLn (fM (1 :: Int)) >> putStrLn (fN True)
"#,
            &["CM", "CN"],
            "M-default\nN-default\n",
        ),
        // two dictionaries in one function
        (
            r#"module Main where

import qualified M
import qualified N

both :: (M.Pretty a, N.Pretty b) => a -> b -> String
both a b = M.pretty a ++ " " ++ N.pretty b ++ " " ++ show (N.size b)

main :: IO ()
main = putStrLn (both (1 :: Int) True)
"#,
            &["M", "N"],
            "M-int N-bool 7\n",
        ),
    ]);
}

#[test]
fn adr0180_i2_unimported_module_changes_nothing() {
    let main = r#"module Main where

import CM (fM)

main :: IO ()
main = putStrLn (fM (1 :: Int))
"#;
    for modules in [&["CM", "CN"][..], &["CN", "CM"][..]] {
        assert_e2e_wasm_and_native(&[compile(main, modules).core], "M-default\n");
    }
    // Nor does a message change.
    let wrong = r#"module Main where

import M

main :: IO ()
main = putStrLn (showM True)
"#;
    let alone = try_compile(wrong, &["M"]).unwrap_err();
    assert!(alone.contains("no instance for 'M.Pretty Bool'"), "{alone}");
    for modules in [&["M", "N"][..], &["N", "M"][..]] {
        assert_eq!(try_compile(wrong, modules).unwrap_err(), alone);
    }
}

#[test]
fn adr0180_i3_class_names_resolve_in_scope() {
    check_errors(&[
        // ambiguous
        (
            r#"module Main where

import M
import N

instance Pretty Char where
  pretty _ = "c"

main :: IO ()
main = return ()
"#,
            &["M", "N"],
            "ambiguous class 'Pretty': M.Pretty, N.Pretty",
        ),
        // own and imported
        (
            r#"module Main where

import M

class Pretty a where
  other :: a -> Int

f :: Pretty a => a -> Int
f _ = 1

main :: IO ()
main = return ()
"#,
            &["M"],
            "ambiguous class 'Pretty': M.Pretty, Main.Pretty",
        ),
        // not imported
        (
            r#"module Main where

import M (showM)

instance Pretty Char where
  pretty _ = "c"

main :: IO ()
main = return ()
"#,
            &["M"],
            "unknown class 'Pretty'",
        ),
        // not imported in a context
        (
            r#"module Main where

import M (showM)

f :: Pretty a => a -> Int
f _ = 1

main :: IO ()
main = return ()
"#,
            &["M"],
            "unknown class 'Pretty'",
        ),
        // not imported superclass
        (
            r#"module Main where

import M (showM)

class Pretty a => Sub a where
  sub :: a -> Int

main :: IO ()
main = return ()
"#,
            &["M"],
            "unknown class 'Pretty'",
        ),
        // not imported deriving
        (
            r#"module Main where

import Prelude hiding (Show)

data T = T deriving (Show)

main :: IO ()
main = return ()
"#,
            &[],
            "unknown class 'Show'",
        ),
        // type and class
        (
            r#"module Main where

import A
import B

instance T Int where
  t _ = 1

main :: IO ()
main = return ()
"#,
            &["A", "B"],
            "ambiguous class 'T': A.T, B.T",
        ),
        // own type and class
        (
            r#"module Main where

import B

data T = T

instance T Int where
  t _ = 1

main :: IO ()
main = return ()
"#,
            &["B"],
            "ambiguous class 'T': B.T, Main.T",
        ),
        // type only
        (
            r#"module Main where

import A

instance T Int

main :: IO ()
main = return ()
"#,
            &["A"],
            "'T' is not a class",
        ),
        // unqualified name of a qualified import
        (
            r#"module Main where

import qualified M

instance Pretty Char where
  pretty _ = "c"

main :: IO ()
main = return ()
"#,
            &["M"],
            "unknown class 'Pretty'",
        ),
    ]);
    check_runs(&[
        // one class by two paths
        (
            r#"module Main where

import M
import R

instance Pretty Char where
  pretty _ = "char"

main :: IO ()
main = putStrLn (showM 'x')
"#,
            &["M", "R"],
            "char\n",
        ),
        // qualified heads
        (
            r#"module Main where

import qualified M
import qualified N

instance M.Pretty Char where
  pretty _ = "M-char"

instance N.Pretty Char where
  size _ = 3
  pretty _ = "N-char"

main :: IO ()
main = putStrLn (M.showM 'x') >> putStrLn (N.showN 'x')
"#,
            &["M", "N"],
            "M-char\nN-char3\n",
        ),
        // reexported class
        (
            r#"module Main where

import qualified R
import M (showM)

instance R.Pretty Char where
  pretty _ = "R-char"

main :: IO ()
main = putStrLn (showM 'x')
"#,
            &["M", "R"],
            "R-char\n",
        ),
        // own class by module name
        (
            r#"module Main where

import M

class Pretty a where
  other :: a -> Int

instance Main.Pretty Char where
  other _ = 4

f :: Main.Pretty a => a -> Int
f = other

main :: IO ()
main = print (f 'x')
"#,
            &["M"],
            "4\n",
        ),
        // has call stack
        (
            r#"module Main where

import GHC.Stack (HasCallStack)
import qualified GHC.Stack as S

f :: HasCallStack => Int -> Int
f x = x + 1

g :: (S.HasCallStack, Show a) => a -> String
g = show

main :: IO ()
main = print (f 1) >> putStrLn (g True)
"#,
            &[],
            "2\nTrue\n",
        ),
        // standard reexports
        (
            r#"module Main where

import qualified Control.Monad as M
import qualified Control.Monad.State.Strict as S
import qualified Data.Array as A
import qualified Data.Array.Unboxed as U
import qualified GHC.Exts as E
import qualified Numeric as F

mapTwice :: M.Functor f => (a -> a) -> f a -> f a
mapTwice f = M.fmap f . M.fmap f

twice :: M.Monad m => m a -> m a
twice m = m M.>> m

refuse :: M.MonadFail m => m a
refuse = M.fail "no"

line :: S.MonadIO m => String -> m ()
line s = S.liftIO (putStrLn s)

place :: A.Ix i => (i, i) -> i -> Int
place = A.index

width :: U.Ix i => (i, i) -> Int
width = U.rangeSize

text :: E.IsString s => s
text = E.fromString "text"

root :: F.Floating a => a -> a
root = F.sqrt

main :: IO ()
main = do
  print (mapTwice (+ 1) [1 :: Int, 2])
  twice (putStrLn "x")
  print (refuse :: Maybe Int)
  line "io"
  print (place (2, 5) (4 :: Int))
  print (width ('a', 'c'))
  putStrLn text
  print (root 4 :: Double)
"#,
            &[],
            "[3,4]\nx\nx\nNothing\nio\n2\n3\ntext\n2.0\n",
        ),
        // array brings ix
        (
            r#"module Main where

import Data.Array

f :: Ix i => i -> i
f i = head (range (i, i))

main :: IO ()
main = print (f (3 :: Int))
"#,
            &[],
            "3\n",
        ),
    ]);
}

#[test]
fn adr0180_i4_builtin_syntax_ignores_user_classes() {
    check_errors(&[
        // derive user class
        (
            r#"module Main where

import Prelude hiding (Show (..))

class Show a where
  show :: a -> String

data T = T deriving (Show)

main :: IO ()
main = return ()
"#,
            &[],
            "deriving Main.Show for 'T' is not supported",
        ),
    ]);
    check_runs(&[
        // show
        (
            r#"module Main where

import Prelude hiding (Show (..))

class Show a where
  show :: a -> String

instance Show Int where
  show _ = "mine"

main :: IO ()
main = putStrLn (show (1 :: Int)) >> print (2 :: Int)
"#,
            &[],
            "mine\n2\n",
        ),
        // show and derived
        (
            r#"module Main where

import Prelude hiding (Show (..))
import qualified Prelude as P

class Show a where
  show :: a -> String

data T = T Int deriving (P.Show)

instance Show T where
  show _ = "mine"

main :: IO ()
main = putStrLn (show (T 1)) >> putStrLn (P.show (T 1))
"#,
            &[],
            "mine\nT 1\n",
        ),
        // derive all beside user classes
        (
            r#"module Main where

import qualified Prelude as P
import Prelude hiding (Eq, Ord, Show, Enum, Bounded)

class Eq a where
  eq :: a -> Int

class Ord a where
  ord :: a -> Int

class Show a where
  sh :: a -> Int

class Enum a where
  en :: a -> Int

class Bounded a where
  bo :: a -> Int

data D = A | B | C deriving (P.Eq, P.Ord, P.Show, P.Enum, P.Bounded)

main :: IO ()
main = print (A == B, A < C, [minBound .. maxBound :: D])
"#,
            &[],
            "(False,True,[A,B,C])\n",
        ),
        // num
        (
            r#"module Main where

import Prelude hiding (Num (..))

class Num a where
  (+) :: a -> a -> a
  fromInteger :: Int -> a

instance Num Bool where
  (+) = (||)
  fromInteger _ = True

main :: IO ()
main = print (2 :: Double) >> print (False + True) >> print (f 3)
  where
    f :: Int -> Int
    f 3 = -4
    f n = n
"#,
            &[],
            "2.0\nTrue\n-4\n",
        ),
        // monad
        (
            r#"module Main where

import Prelude hiding (Monad (..), MonadFail (..))

class Monad m where
  (>>=) :: m a -> Int -> Int
  fail :: m a -> Int

instance Monad Maybe where
  _ >>= n = n
  fail _ = 2

main :: IO ()
main = do
  let xs = [Just 1, Nothing] :: [Maybe Int]
  s <- mapM (\x -> pure x) xs
  print s
  print [y | Just y <- xs]
  print (do { Just y <- xs; [y] })
"#,
            &[],
            "[Just 1,Nothing]\n[1]\n[1]\n",
        ),
        // enum and eq
        (
            r#"module Main where

import Prelude hiding (Enum (..), Eq (..))

class Enum a where
  enumFromTo :: a -> a -> Int

class Eq a where
  (==) :: a -> a -> Int

instance Enum Int where
  enumFromTo _ _ = 0

instance Eq Int where
  _ == _ = 0

f :: Int -> String
f 2 = "two"
f _ = "other"

main :: IO ()
main = print [1 .. 3 :: Int] >> putStrLn (f 2) >> print ((1 :: Int) == 1)
"#,
            &[],
            "[1,2,3]\ntwo\n0\n",
        ),
        // is string
        (
            r#"{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.String as S
import qualified Data.Text as T
import qualified Data.Text.IO as T

class IsString a where
  fromString :: a -> Int

instance IsString T.Text where
  fromString _ = 5

main :: IO ()
main = T.putStrLn "text" >> print (fromString ("x" :: T.Text))
"#,
            &[],
            "text\n5\n",
        ),
    ]);
}

#[test]
fn adr0180_i5_instance_symbols_are_unique() {
    check_runs(&[
        // same named types
        (
            r#"module Main where

import qualified TA
import qualified TB

class Tag a where
  tag :: a -> String

instance Tag TA.T where
  tag _ = "A"

instance Tag TB.T where
  tag _ = "B"

main :: IO ()
main = putStrLn (tag TA.T) >> putStrLn (tag TB.T)
"#,
            &["TA", "TB"],
            "A\nB\n",
        ),
        // names that clean to one symbol
        (
            r#"module Main where

class C' a where
  f :: a -> String
  f _ = "prime"

class C_p a where
  g :: a -> String
  g _ = "g"
  f_2 :: a -> String
  f_2 _ = "f_2"

data T' = T'
data T_p = T_p

instance C' T' where

instance C' T_p where
  f _ = "own"

instance C_p T'
instance C_p T_p

main :: IO ()
main = mapM_ putStrLn [f T', f T_p, g T', f_2 T_p]
"#,
            &[],
            "prime\nown\ng\nf_2\n",
        ),
        // functions named like symbols
        (
            r#"module Main where

class C a where
  f :: a -> String
  f _ = "default"

instance C Int
instance C Bool where
  f _ = "bool"

dm_C_f :: Int -> String
dm_C_f _ = "user default"

inst_Main__C_Prelude__Int :: String
inst_Main__C_Prelude__Int = "user instance"

inst_Main__C_Prelude__Bool__f :: Bool -> String
inst_Main__C_Prelude__Bool__f _ = "user method"

main :: IO ()
main = mapM_ putStrLn
  [ f (1 :: Int), f True, dm_C_f 1
  , inst_Main__C_Prelude__Int, inst_Main__C_Prelude__Bool__f True ]
"#,
            &[],
            "default\nbool\nuser default\nuser instance\nuser method\n",
        ),
        // same method of two cleaned classes
        (
            r#"module Main where

import qualified Q

class C' a where
  f :: a -> String
  f _ = "prime"

instance C' Int

main :: IO ()
main = putStrLn (f (1 :: Int)) >> putStrLn (Q.f (1 :: Int))
"#,
            &["Q"],
            "prime\nplain\n",
        ),
    ]);
}

#[test]
fn adr0180_i5_symbols_depend_on_the_input_only() {
    let main = r#"module Main where

import M (showM)
import N (showN)
import qualified Q

class C' a where
  f :: a -> String
  f _ = "prime"

class C_p a where
  f_2 :: a -> String
  f_2 _ = "f_2"

instance C' Int
instance C_p Int

main :: IO ()
main = putStrLn (f (1 :: Int) ++ f_2 (1 :: Int) ++ showM (1 :: Int) ++ showN True)
"#;
    // ADR 0240: keep every dictionary, so that `Prelude__dm_Show_show` is not dropped by ADR 0178.
    let core = || compile_keeping_instances(main, &["M", "N", "Q"]).core;
    let first = core();
    assert_unique_symbols(&first);
    assert_eq!(first, core());
    let names: BTreeSet<&str> = first.funcs.iter().map(|f| f.name.as_str()).collect();
    // The later instance of the two whose names become equal gets the number.
    for name in [
        "M__inst_M__Pretty_Prelude__Int",
        "N__inst_N__Pretty_Prelude__Int__pretty",
        "Main__inst_Main__C_p_Prelude__Int",
        "Main__inst_Main__C_p_Prelude__Int_2",
        "Prelude__dm_Show_show",
    ] {
        assert!(names.contains(name), "no {name}");
    }
    let mut ctors = BTreeSet::new();
    for c in &first.ctors {
        assert!(
            ctors.insert(&c.name),
            "two constructors are named {}",
            c.name
        );
    }
    for name in [
        "_Dict_M.Pretty",
        "_Dict_N.Pretty",
        "_Dict_Main.C'",
        "_Dict_Main.C_p",
    ] {
        assert!(ctors.contains(&name.to_owned()), "no {name}");
    }
}

#[test]
fn adr0180_i6_resolve_instance_takes_qualified_class() {
    let main = r#"module Lib (viaM, viaN, eq) where

import qualified M
import qualified N

viaM :: M.Pretty a => a -> String
viaM = M.pretty

viaN :: N.Pretty a => a -> String
viaN = N.pretty

eq :: Eq a => a -> a -> Bool
eq = (==)
"#;
    let i = compile(main, &["M", "N"]).interface;
    let int = tcon("Prelude.Int");
    // The class of the signature, passed on as it is.
    let class = |f: &str| {
        let e = i.exports.iter().find(|e| e.name == f).expect("an export");
        e.scheme.preds[0].class.clone()
    };
    assert_eq!(
        [class("viaM"), class("viaN"), class("eq")],
        ["M.Pretty", "N.Pretty", "Prelude.Eq"]
    );
    let symbol = |class: &str| {
        i.resolve_instance(class, std::slice::from_ref(&int))
            .unwrap()
            .core_symbol
    };
    assert_eq!(symbol(&class("viaM")), "M__inst_M__Pretty_Prelude__Int");
    assert_eq!(symbol(&class("viaN")), "N__inst_N__Pretty_Prelude__Int");
    assert_eq!(
        symbol(&class("eq")),
        "Prelude__inst_Prelude__Eq_Prelude__Int"
    );
    for class in ["Pretty", "Eq", "Main.Pretty"] {
        let missing = Pred::new(class, int.clone());
        assert_eq!(
            i.resolve_instance(class, std::slice::from_ref(&int)),
            Err(HaskellDictError::NoInstance(missing))
        );
    }
}

/// `core` as text without the integer kinds of root ADR 0471, which say what the operations are
/// and change none of them.
fn without_int_kinds(core: &str) -> String {
    ["Wrap64", "Exact", "Unresolved"]
        .iter()
        .fold(core.to_owned(), |text, kind| {
            text.replace(&format!("kind: {kind}, "), "")
        })
}

/// `core` as text without the names of dictionaries and instances and without constructor
/// tags, and the numbers of fields of the constructors.
fn shape(core: &FrontendCoreModule) -> (usize, u64, u64) {
    let funcs = without_int_kinds(&format!("{:?}", core.funcs));
    let mut out = String::with_capacity(funcs.len());
    for (i, part) in funcs.split('"').enumerate() {
        if i % 2 == 0 {
            // Outside quotes: drop the number after `tag: `.
            for (j, p) in part.split("tag: ").enumerate() {
                let digits = |c: char| j > 0 && c.is_ascii_digit();
                out.push_str(p.trim_start_matches(digits));
            }
        } else if !part.contains("__inst_") && !part.starts_with("_Dict_") {
            out.push_str(part);
        }
        out.push('"');
    }
    let mut arities: Vec<usize> = core.ctors.iter().map(|c| c.arity).collect();
    arities.sort_unstable();
    (
        core.funcs.len(),
        fnv1a64(&out),
        fnv1a64(&format!("{arities:?}")),
    )
}

/// The output contains the base library, so the expected values change with it. ADR 0180 kept those
/// of the commit before it; the present one reflects `f24b7c08`, which replaced `IOException`
/// (5 fields) with GHC 9.10.3's `IOError` (6 fields) and added `GHC.Internal.CInt` to
/// `BEFORE_EXCEPTIONS`, (for `Data.Map`) `c3751fb9` (ADR 0353), which expanded
/// `_Dict_Foreign.Storable.Storable` from 6 to 8 fields (`peekElemOff`, `pokeElemOff`), and root
/// ADR 0250 and 0251, which added `MaskingState` and `BlockedIndefinitelyOnSTM` in
/// `GHC.Internal.Exception`, on top of the modules of containers
/// (ADR 0199), on top of root ADR 0281, which changed the spelling of
/// symbols, on top of ADR 0200, which adds `sconcat`
/// to the dictionaries of `Semigroup`, on top of ADR 0186, which removes
/// the constructors of `newtype`s, on top of ADR 0197, whose
/// `Foldable` has more methods and is what `mapM_` uses, on top of the `IsList` instances of `Data.Map` and
/// `Data.Set` (ADR 0183), on top of the loops of the list functions, ADR 0204, whose functions at
/// the end of the Prelude move the numbers in the names of later modules, on top of ADR 0199, which
/// changed `Data.Map`, ADR 0236, whose library modules import more of each other, root ADR 0185,
/// which computes `Integer` with the shared builtins, ADR 0183, which matches consecutive
/// `let !p = e` in order, ADR 0220, which evaluates the top-level values once, ADR 0175, ADR 0173, ADR 0187,
/// which lifts the local functions, and ADR 0178, which drops the base library functions that the
/// program does not reach.
#[test]
fn adr0180_i7_output_is_unchanged_up_to_renaming() {
    let classes = r#"module Main where

data Shape a = Circle a | Rect { width :: a, height :: a }
  deriving (Eq, Ord, Show)

class Area s where
  area :: s -> Int
  area _ = 0
  twice :: s -> Int
  twice s = 2 * area s

instance Area Bool

instance Area a => Area (Shape a) where
  area (Circle r) = 3 * area r
  area (Rect w h) = area w * area h

instance Area Int where
  area n = n

instance Area a => Area [a] where
  area = sum . map area

largest :: (Area a, Ord a) => [a] -> Int
largest xs = area (maximum xs)

main :: IO ()
main = do
  print (Rect 1 2 == Rect 1 (2 :: Int))
  print (twice [Circle (2 :: Int), Rect 3 4])
  print (largest [1, 2 :: Int], area True)
  print (fmap (+ 1) (Just 2.5))
"#;
    let monads = r#"module Main where

import qualified Data.Map as M

newtype Parser a = Parser (String -> Maybe (a, String))

run :: Parser a -> String -> Maybe (a, String)
run (Parser p) = p

instance Functor Parser where
  fmap f (Parser p) = Parser (\s -> fmap (\(a, r) -> (f a, r)) (p s))

instance Applicative Parser where
  pure a = Parser (\s -> Just (a, s))
  Parser f <*> p = Parser (\s -> case f s of
    Nothing -> Nothing
    Just (g, r) -> run (fmap g p) r)

instance Monad Parser where
  Parser p >>= f = Parser (\s -> case p s of
    Nothing -> Nothing
    Just (a, r) -> run (f a) r)

item :: Parser Char
item = Parser (\s -> case s of { [] -> Nothing; (c:cs) -> Just (c, cs) })

main :: IO ()
main = do
  print (run (do { a <- item; _ <- item; b <- item; return [a, b] }) "abcd")
  print (M.toList (M.fromList [(c, 1 :: Int) | c <- "abca"]))
  mapM_ print [1 .. 3 :: Int]
"#;
    assert_eq!(
        [classes, monads].map(|main| shape(&compile(main, &[]).core)),
        [
            (458, 1_110_079_194_055_788_331, 15_471_769_527_029_437_612),
            (398, 7_387_421_951_001_560_702, 4_695_751_648_751_298_787),
        ]
    );
}
