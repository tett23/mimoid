//! Root ADR 0221: the constraints of type classes, in the way of GHC.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, HaskellDictError, compile_program_with_options,
};
use mimoid_hs::types::{Pred, Ty, list, tcon};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, fnv1a64};

fn try_compile(src: &str) -> Result<HaskellCompileOutput, String> {
    let source = SourceText::utf8("Main.hs", src);
    compile_program_with_options(&[source], &HaskellCompileOptions::default())
}

fn compile(src: &str) -> HaskellCompileOutput {
    try_compile(src).unwrap_or_else(|e| panic!("{e}\n{src}"))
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
/// tags, and the numbers of fields of the constructors (as in ADR 0180).
fn shape(core: &FrontendCoreModule) -> (usize, u64, u64) {
    let funcs = without_int_kinds(&format!("{:?}", core.funcs));
    let mut out = String::with_capacity(funcs.len());
    for (i, part) in funcs.split('"').enumerate() {
        if i % 2 == 0 {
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

/// The expected values were of the solver before stage 1 (`eed9f81`). Root ADR 0185, ADR 0236, the
/// loops of the list functions, the `IsList` instances of ADR 0183, ADR 0197, the messages of
/// ADR 0297 and the `sconcat` of ADR 0200 changed them with the base library, and root ADR 0281 with
/// the spelling of symbols, and ADR 0199 with the modules of containers. `c3751fb9` (ADR 0353)
/// expanded `_Dict_Foreign.Storable.Storable` from 6 to 8 fields (`peekElemOff`, `pokeElemOff`),
/// `f24b7c08` replaced `IOException` (5 fields) with `IOError` (6 fields) and added
/// `GHC.Internal.CInt` to `BEFORE_EXCEPTIONS`, and root ADR 0250 and 0251 added `MaskingState`
/// and `BlockedIndefinitelyOnSTM` in `GHC.Internal.Exception`. They change with both: take them again, then, at the commit before and after the change of the solver.
#[test]
fn adr0221_i11_single_parameter_output_is_unchanged() {
    let program = r##"module Main where

import qualified Data.Map as M

class Show a => Named a where
  name :: a -> String
  name = show
  both :: Show b => a -> b -> String
  both x y = name x ++ show y

class (Named a, Ord a) => Ranked a where
  rank :: a -> Int
  best :: [a] -> a
  best = maximum

data Color = Red | Green | Blue deriving (Eq, Ord, Show, Enum, Bounded)
data Pair a b = Pair a b deriving (Eq, Ord, Show)

instance Named Color
instance Ranked Color where
  rank = fromEnum

instance Named Int where
  name n = "#" ++ show n
instance Ranked Int where
  rank n = n

instance (Named a, Named b) => Named (Pair a b) where
  name (Pair a b) = name a ++ "/" ++ name b
instance (Ranked a, Ranked b) => Ranked (Pair a b) where
  rank (Pair a b) = 10 * rank a + rank b

class Container f where
  empty :: f a
  insert :: a -> f a -> f a
  toL :: f a -> [a]

newtype Stack a = Stack [a]

instance Container Stack where
  empty = Stack []
  insert x (Stack xs) = Stack (x : xs)
  toL (Stack xs) = xs

fill :: Container f => [a] -> f a
fill = foldr insert empty

describe :: Ranked a => [a] -> String
describe xs = name (best xs) ++ show (rank (best xs)) ++ both (head xs) (length xs)

total xs = sum (map rank xs)

main :: IO ()
main = do
  putStrLn (describe [Red, Blue, Green])
  putStrLn (describe [Pair (1 :: Int) Green, Pair 1 Blue])
  print (total [Red, Green], total [3 :: Int, 4])
  print (toL (insert 'x' (fill "yz" :: Stack Char)))
  print (M.toList (M.fromList [(name c, [rank c]) | c <- [minBound .. maxBound :: Color]]))
"##;
    let out = compile(program);
    assert_e2e_wasm_and_native(
        std::slice::from_ref(&out.core),
        "Blue2Red3\n#1/Blue12#1/Green2\n(1,7)\n\"xyz\"\n[(\"Blue\",[2]),(\"Green\",[1]),(\"Red\",[0])]\n",
    );
    assert_eq!(
        shape(&out.core),
        (499, 1_588_928_927_895_424_311, 7_672_479_546_716_160_527)
    );
}

/// The dictionary of a superclass is at the type of the constraint, not at the class variable.
#[test]
fn adr0221_i1_superclass_constraints_keep_their_types() {
    let out = compile(
        r#"module Main where

class Label a where
  label :: a -> String

instance Label Int where
  label n = "int " ++ show n

instance Label a => Label [a] where
  label = concatMap label

class Label [a] => Items a where
  items :: a -> [a]

instance Items Int where
  items n = [n, n + 1]

labels :: Items a => a -> String
labels x = label (items x)

main :: IO ()
main = putStrLn (labels (3 :: Int))
"#,
    );
    assert_e2e_wasm_and_native(std::slice::from_ref(&out.core), "int 3int 4\n");
    let resolved = out
        .interface
        .resolve_instance("Main.Items", &[tcon("Prelude.Int")])
        .expect("an instance");
    assert_eq!(resolved.core_symbol, "Main__inst_Main__Items_Prelude__Int");
    assert_eq!(
        Pred::new("Main.Label", list(Ty::Gen(0))).to_string(),
        "Main.Label ([a])"
    );
}

#[test]
fn adr0221_i1_class_arguments_are_counted() {
    for (decls, message) in [
        (
            "f :: Eq a b => a -> b -> Bool\nf _ _ = True\n",
            "class 'Eq' takes 1 type argument, but 'Eq a b' gives 2",
        ),
        (
            "f :: Later a a => a -> a\nf x = x\nclass Later a where\n  later :: a\n",
            "class 'Main.Later' takes 1 type argument, but 'Later a a' gives 2",
        ),
        (
            "class C a where\n  c :: a\ninstance C Int Bool where\n  c = 1\n",
            "class 'Main.C' takes 1 type argument, but 'instance Main.C Int Bool' gives 2",
        ),
        (
            "class B a => A a where\n  a :: a\nclass A a => B a where\n  b :: a\n",
            "superclass cycle for class 'Main.A'",
        ),
        (
            "class C [a] => C a where\n  c :: a\n",
            "superclass cycle for class 'Main.C'",
        ),
    ] {
        let src = format!("module Main where\n\n{decls}\nmain :: IO ()\nmain = return ()\n");
        let error = try_compile(&src).err().unwrap_or_default();
        assert!(error.contains(message), "{src}\n{error}");
    }
}

/// The equalities of an instance and of a function are in the interface, and choose the types of
/// the instance.
#[test]
fn adr0221_i1_interface_has_equalities_and_type_instances() {
    let out = compile(
        r#"{-# LANGUAGE TypeFamilies #-}
module Main where

class Container c where
  type Elem c
  toL :: c -> [Elem c]

instance Container [a] where
  type Elem [a] = a
  toL = id

class Shown a where
  shown :: a -> String

instance (Container [a], Elem [a] ~ b, Show b) => Shown [a] where
  shown = concatMap show . toL

instance (a ~ Int) => Shown (Maybe a) where
  shown = maybe "" show

total :: (Container c, Elem c ~ Int) => c -> Int
total = sum . toL

main :: IO ()
main = putStrLn (shown [True] ++ shown (Just 2) ++ show (total [1, 2]))
"#,
    );
    assert_e2e_wasm_and_native(std::slice::from_ref(&out.core), "True23\n");
    let int = || tcon("Prelude.Int");
    let elem = |t: Ty| Ty::App(Box::new(tcon("Main.Elem")), Box::new(t));
    let total = out.interface.exports.iter().find(|e| e.name == "total");
    assert_eq!(
        total.expect("an export").scheme.equalities,
        [(elem(Ty::Gen(0)), int())]
    );
    let [family] = &out.interface.family_instances[..] else {
        panic!("one type instance");
    };
    assert_eq!(
        (family.family.as_str(), &family.args[..], &family.result),
        ("Main.Elem", &[list(Ty::Gen(0))][..], &Ty::Gen(0))
    );
    let resolve = |t: Ty| out.interface.resolve_instance("Main.Shown", &[t]);
    let dict = resolve(list(tcon("Prelude.Bool"))).expect("an instance");
    let args: Vec<&str> = dict.args.iter().map(|d| d.core_symbol.as_str()).collect();
    assert_eq!(args.len(), 2);
    assert!(args[1].ends_with("Show_Prelude__Bool"), "{args:?}");
    let maybe = |t: Ty| Ty::App(Box::new(tcon("Prelude.Maybe")), Box::new(t));
    assert!(resolve(maybe(int())).is_ok());
    assert!(matches!(
        resolve(maybe(tcon("Prelude.Bool"))),
        Err(HaskellDictError::NoInstance(_))
    ));
    // The types that the caller passes can be type families.
    assert_eq!(resolve(maybe(elem(list(int())))), resolve(maybe(int())));
}
