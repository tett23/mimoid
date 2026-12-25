//! Root ADR 0221 stage 2a: solving the constraints of type classes, in the way of GHC.
//!
//! The expected output is that of GHC 9.10.3.

use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, HaskellDictError, compile_program_with_options,
};
use mimoid_hs::types::{Pred, Ty, list, tapp, tcon};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::time::{Duration, Instant};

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

fn assert_error(src: &str, message: &str) {
    let error = try_compile(src).err().unwrap_or_default();
    assert!(error.contains(message), "{src}\n{error}");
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
fn adr0221_i1_classes_with_any_number_of_parameters() {
    assert_prints(
        r#"module Main where

class N where
  n :: Int

instance N where
  n = 3

class Conv a b where
  conv :: a -> b
  convs :: [a] -> [b]
  convs = map conv

instance Conv Int String where
  conv = show

instance Conv Int Bool where
  conv = (> 0)

instance (Conv a c, Conv b d) => Conv (a, b) (c, d) where
  conv (a, b) = (conv a, conv b)

class (Show a, Show b) => P a b where
  p :: a -> b -> String
  p a b = show a ++ show b

instance P Int Bool

both :: P a b => a -> b -> String
both a b = show a ++ p a b

twice :: (N, Conv a a) => a -> a
twice x = conv (conv x `asTypeOf` x)

instance Conv Char Char where
  conv c = if n == 3 then succ c else c

through x = conv (x :: Int)

main :: IO ()
main = do
  print n
  print (conv (3 :: Int) :: String, conv (3 :: Int) :: Bool)
  print (convs [0, 1 :: Int] :: [Bool])
  print (conv (1 :: Int, 2 :: Int) :: (Bool, String))
  putStrLn (both (1 :: Int) True)
  print (twice 'a')
  print (through 5 :: String, through 0 :: Bool)
"#,
        "3\n(\"3\",True)\n[False,True]\n(True,\"2\")\n11True\n'c'\n(\"5\",False)\n",
    );
    assert_error(
        "module Main where\n\nclass Conv a b where\n  conv :: a -> b\n\ninstance Conv Int String where\n  conv = show\n\nmain :: IO ()\nmain = print (length (conv (3 :: Int)))\n",
        "ambiguous type variable: cannot choose an instance for",
    );
    assert_error(
        "module Main where\n\nclass Conv a b where\n  conv :: a -> b -> String\n\ninstance Conv Int Bool where\n  conv a b = show (a, b)\n\nmain :: IO ()\nmain = putStrLn (conv 3 True)\n",
        "ambiguous type variable: cannot choose an instance for",
    );
}

const CLASS_C: &str = "class C a where\n  c :: a -> String\n";

fn with_class_c(instances: &[&str], rest: &str) -> String {
    format!(
        "module Main where\n\n{CLASS_C}\n{}\n{rest}",
        instances.join("\n")
    )
}

#[test]
fn adr0221_i2_instance_order_does_not_matter() {
    let list_of = |pragma: &str| format!("instance {pragma}C [a] where\n  c _ = \"list\"\n");
    let string = |pragma: &str| format!("instance {pragma}C [Char] where\n  c _ = \"str\"\n");
    let main = "main :: IO ()\nmain = putStrLn (c \"a\" ++ c [True])\n";
    let main_string = "main :: IO ()\nmain = putStrLn (c \"a\")\n";
    let main_bool = "main :: IO ()\nmain = putStrLn (c [True])\n";
    let rigid = "f :: [a] -> String\nf = c\n\nmain :: IO ()\nmain = putStrLn (f [True])\n";
    let overlap = "overlapping instances for 'Main.C String': Main.C [a], Main.C String";

    // The instances, the rest of the program, and the output or the error of either order.
    let mut printed = Vec::new();
    for (general, special) in [
        ("{-# OVERLAPPABLE #-} ", ""),
        ("", "{-# OVERLAPPING #-} "),
        ("{-# OVERLAPS #-} ", ""),
        ("", "{-# overlaps #-} "),
        ("{-# INCOHERENT #-} ", ""),
    ] {
        let decls = [list_of(general), string(special)];
        for order in orders(&[&decls[0], &decls[1]]) {
            printed.push((with_class_c(&order, main), "strlist\n"));
        }
        for order in orders(&[&decls[0], &decls[1]]) {
            let src = with_class_c(&order, rigid);
            if general.contains("INCOHERENT") {
                printed.push((src, "list\n"));
            } else {
                assert_error(&src, "overlapping instances for 'Main.C [");
            }
        }
    }
    let decls = [list_of(""), string("")];
    for order in orders(&[&decls[0], &decls[1]]) {
        printed.push((with_class_c(&order, main_bool), "list\n"));
        let error = try_compile(&with_class_c(&order, main_string)).err();
        let error = error.unwrap_or_default();
        assert!(
            error.contains(overlap)
                || error.contains(
                    "overlapping instances for 'Main.C String': Main.C String, Main.C [a]"
                ),
            "{error}"
        );
    }
    // Two steps of overlap. An instance that is not coherent does not stop the choice of another.
    let any = "instance {-# OVERLAPPABLE #-} C a where\n  c _ = \"any\"\n";
    let decls = [any.to_owned(), list_of("{-# OVERLAPPABLE #-} "), string("")];
    for order in orders(&[&decls[0], &decls[1], &decls[2]]) {
        printed.push((
            with_class_c(
                &order,
                "main :: IO ()\nmain = putStrLn (c 'a' ++ c [True] ++ c \"a\")\n",
            ),
            "anyliststr\n",
        ));
    }
    let decls = [list_of(""), string("{-# INCOHERENT #-} ")];
    for order in orders(&[&decls[0], &decls[1]]) {
        printed.push((with_class_c(&order, rigid), "list\n"));
    }
    // One program with a class for each case, because building a program is slow.
    let mut src = "module Main where\n".to_owned();
    let mut runs = String::new();
    let mut output = String::new();
    for (i, (case, expected)) in printed.iter().enumerate() {
        let case = case
            .replace("class C ", &format!("class C{i} "))
            .replace("C a where", &format!("C{i} a where"))
            .replace("C [", &format!("C{i} ["))
            .replace("c _", &format!("c{i} _"))
            .replace("c ::", &format!("c{i} ::"))
            .replace("c '", &format!("c{i} '"))
            .replace("c [", &format!("c{i} ["))
            .replace("c \"", &format!("c{i} \""))
            .replace("f = c", &format!("f{i} = c{i}"))
            .replace("f ::", &format!("f{i} ::"))
            .replace("(f ", &format!("(f{i} "))
            .replace("main", &format!("main{i}"));
        src += case.trim_start_matches("module Main where\n");
        runs += &format!("  main{i}\n");
        output += expected;
    }
    src += &format!("\nmain :: IO ()\nmain = do\n{runs}");
    assert_prints(&src, &output);

    let duplicate = "instance C [b] where\n  c _ = \"again\"\n";
    assert_error(
        &with_class_c(&[&list_of("{-# OVERLAPPING #-} "), duplicate], main),
        "duplicate instance 'Main.C [a]'",
    );
}

#[test]
fn adr0221_i3_constraints_wait_for_their_types() {
    let deferred = |instances: &str, annotation: &str| {
        with_class_c(
            &[instances],
            &format!(
                "main :: IO ()\nmain = putStrLn ((\\x{annotation} -> let r = c [x] in if x == 'a' then r else \"\") 'a')\n"
            ),
        )
    };
    for instances in [
        "instance C [Char] where\n  c = id\n",
        "instance {-# OVERLAPPABLE #-} C [a] where\n  c _ = \"list\"\n\ninstance C [Char] where\n  c = id\n",
    ] {
        assert_prints(&deferred(instances, ""), "a\n");
        assert_prints(
            &deferred(instances, "").replace("\\x ->", "\\(x :: Char) ->"),
            "a\n",
        );
    }
    // The constraint becomes a part of the inferred type.
    let inferred = with_class_c(
        &[
            "instance {-# OVERLAPPABLE #-} C [a] where\n  c _ = \"list\"\n",
            "instance C [Char] where\n  c _ = \"str\"\n",
        ],
        "r x = c [x]\n\nmain :: IO ()\nmain = putStrLn (r 'a' ++ r True)\n",
    );
    assert_prints(&inferred, "strlist\n");
}

/// A method may use its own instance, and what a signature assumes goes before the instances.
#[test]
fn adr0221_i1_assumptions_come_first() {
    assert_prints(
        r#"module Main where

class C a where
  c :: a -> String
  d :: a -> String

instance {-# OVERLAPPABLE #-} C [a] where
  c _ = "list"
  d x = c x

instance {-# OVERLAPPING #-} C [Char] where
  c _ = "str"
  d _ = "dstr"

given :: C [a] => a -> String
given x = c [x]

shown :: Show [a] => a -> String
shown x = show [x]

same :: Eq (Maybe a) => a -> Bool
same x = Just x == Just x

main :: IO ()
main = do
  putStrLn (d [True] ++ d "a")
  putStrLn (given 'a' ++ given True)
  putStrLn (shown 'a')
  print (same (1 :: Int))
"#,
        "listdstr\nstrlist\n\"a\"\nTrue\n",
    );
    assert_error(
        &with_class_c(
            &["instance C [Char] where\n  c _ = \"str\"\n"],
            "f :: [a] -> String\nf = c\n\nmain :: IO ()\nmain = putStrLn (f \"a\")\n",
        ),
        "no instance for 'Main.C [",
    );
}

const FIX: &str = "newtype Fix f = Fix (f (Fix f))\n\ninstance Show (f (Fix f)) => Show (Fix f) where\n  showsPrec d (Fix x) = showParen (d > 10) (showString \"Fix \" . showsPrec 11 x)\n\ninstance Eq (f (Fix f)) => Eq (Fix f) where\n  Fix x == Fix y = x == y\n\ninstance (Ord (f (Fix f)), Eq (f (Fix f))) => Ord (Fix f) where\n  compare (Fix x) (Fix y) = compare x y\n";

#[test]
fn adr0221_i13_cyclic_dictionaries() {
    assert_prints(
        &format!(
            r#"module Main where

{FIX}
data L a r = N | L a r deriving (Show, Eq, Ord)

class A a where
  a :: a -> Int

class B a where
  b :: a -> Int

instance B Int => A Int where
  a _ = 3

instance A Int => B Int where
  b x = a x

class S a where
  s :: a -> Int

class S a => K a where
  k :: a -> Int

instance K a => S [a] where
  s _ = 1

instance S [a] => S (Maybe a) where
  s _ = 2

instance S (Maybe Int) => K Int where
  k _ = 4

instance S Int where
  s _ = 5

inside :: (Show a, Ord a) => a -> a -> String
inside x y = show (one x) ++ show (one x < one y, one x == one x)
  where one z = Fix (L z (Fix N))

main :: IO ()
main = do
  print (Fix (Just (Fix Nothing)))
  print (Fix [Fix [], Fix [Fix []]] < Fix [Fix [Fix []]], Fix (Just (Fix Nothing)) == Fix Nothing)
  print (b (1 :: Int), a (1 :: Int))
  print (s (Just (1 :: Int)), k (1 :: Int), s [1 :: Int])
  putStrLn (inside 'a' 'b')
  putStrLn (inside True False)
"#
        ),
        "Fix (Just (Fix Nothing))\n(True,False)\n(3,3)\n(2,4,1)\nFix (L 'a' (Fix N))(True,True)\nFix (L True (Fix N))(False,True)\n",
    );
}

#[test]
fn adr0221_i12_solving_terminates() {
    for (instance, message) in [
        // Deeper and deeper contexts, larger and larger types, and more and more constraints.
        ("instance C [a] => C a", "goes deeper than 200"),
        ("instance C (a, a) => C a", "needs too large a type"),
        (
            "instance (C (Maybe a), C [a]) => C a",
            "needs too many constraints",
        ),
    ] {
        let src = format!(
            "module Main where\n\nclass C a where\n  c :: a -> Int\n\n{instance} where\n  c _ = 1\n\nmain :: IO ()\nmain = print (c 'a')\n"
        );
        let start = Instant::now();
        assert_error(&src, &format!("solving 'Main.C Char' {message}"));
        assert!(start.elapsed() < Duration::from_secs(10), "{instance}");
    }
}

#[test]
fn adr0221_i10_resolve_matches_inference() {
    let out = compile(&format!(
        r#"module Main where

{FIX}
class Conv a b where
  conv :: a -> b

instance Conv Int Bool where
  conv = (> 0)

instance {{-# OVERLAPPABLE #-}} Conv a b => Conv [a] [b] where
  conv = map conv

instance Conv [Int] [Bool] where
  conv _ = []

instance Conv Char [a] where
  conv _ = []

instance Conv Char [Int] where
  conv _ = [1]

main :: IO ()
main = return ()
"#
    ));
    let (int, char, bool) = (
        tcon("Prelude.Int"),
        tcon("Prelude.Char"),
        tcon("Prelude.Bool"),
    );
    let resolve = |a: &Ty, b: &Ty| {
        out.interface
            .resolve_instance("Main.Conv", &[a.clone(), b.clone()])
    };
    let wanted = |a: &Ty, b: &Ty| Pred {
        class: "Main.Conv".to_owned(),
        args: vec![a.clone(), b.clone()],
    };
    let symbol = |a: &Ty, b: &Ty| resolve(a, b).map(|d| (d.core_symbol, d.args.len()));
    let stem = "Main__inst_Main__Conv_";
    assert_eq!(
        symbol(&int, &bool),
        Ok((format!("{stem}Prelude__Int__Prelude__Bool"), 0))
    );
    let (ints, bools) = (list(int.clone()), list(bool.clone()));
    assert_eq!(symbol(&ints, &bools).map(|d| d.1), Ok(0));
    assert_eq!(symbol(&list(ints), &list(bools)).map(|d| d.1), Ok(1));
    assert_eq!(symbol(&char, &list(char.clone())).map(|d| d.1), Ok(0));
    assert_eq!(
        resolve(&char, &list(int.clone())),
        Err(HaskellDictError::Overlapping(wanted(
            &char,
            &list(int.clone())
        )))
    );
    assert_eq!(
        resolve(&bool, &int),
        Err(HaskellDictError::NoInstance(wanted(&bool, &int)))
    );
    let one = [int.clone()];
    assert!(matches!(
        out.interface.resolve_instance("Main.Conv", &one),
        Err(HaskellDictError::NoInstance(_))
    ));
    let fix = tapp(tcon("Main.Fix"), tcon("Prelude.Maybe"));
    assert_eq!(
        out.interface
            .resolve_instance("Prelude.Show", std::slice::from_ref(&fix)),
        Err(HaskellDictError::TooDeep(Pred::new("Prelude.Show", fix)))
    );
}

/// `m ~ St (World m)` decides `m`, because `World (St s)` is `s`.
#[test]
fn a_variable_can_be_equal_to_a_type_with_a_family_of_it() {
    assert_prints(
        r#"{-# LANGUAGE TypeFamilies, RankNTypes, KindSignatures #-}
module Main where
import Data.Kind (Type)
class Monad m => Prim m where { type World m; tick :: Ref (World m) -> m Int }
newtype Ref (s :: Type) = Ref Int
newtype St (s :: Type) a = St a
instance Functor (St s) where fmap f (St a) = St (f a)
instance Applicative (St s) where { pure = St; St f <*> St a = St (f a) }
instance Monad (St s) where St a >>= k = k a
instance Prim (St s) where { type World (St s) = s; tick (Ref n) = St (n + 1) }
run :: (forall s. St s a) -> a
run m = case m of St a -> a
new :: Int -> St s (Ref s)
new n = St (Ref n)
-- `m ~ St (World m)`, where nothing else decides `m`.
withRef :: (forall s. Ref s -> St s a) -> a
withRef k = run (new 1 >>= k)
steps :: (Ref s -> St s b) -> St s b
steps k = new 5 >>= k
count :: (forall s. St s (Ref s)) -> Int
count p = run (p >>= tick)
twice :: (forall s. St s (Ref s)) -> Int
twice p = run (do { r <- p; _ <- tick r; tick r })
main :: IO ()
main = do
  print (count (new 40), twice (new 50))
  print (withRef (\r -> tick r >>= \a -> tick r >>= \b -> return (a, b)))
  print (run (steps (\r -> let go n = if n == 0 then tick r else tick r >> go (n - 1) in go (3 :: Int))))
  print (run (do { r <- new 7; let { t = tick r }; a <- t; b <- tick r; return (a + b) }))
"#,
        "(41,51)\n(2,2)\n6\n16\n",
    );
}

#[test]
fn an_endless_equality_with_a_family_is_an_error() {
    assert_error(
        "{-# LANGUAGE TypeFamilies #-}\nmodule Main where\ntype family F a\ntype instance F [a] = [F a]\nf :: a -> [F a] -> a\nf x _ = x\nmain :: IO ()\nmain = print (length [\\x -> x `seq` f x x])\n",
        "could not decide whether",
    );
}
