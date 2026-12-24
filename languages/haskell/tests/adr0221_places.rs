//! Root ADR 0221 stage 2c: the errors of constraints name the line and the column.
//!
//! The places are those of the first error of GHC 9.10.3, with `UndecidableInstances` for the
//! instance of `L`.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;

/// Lines before the declarations of each program.
const HEADER: &str = "module Main (main) where\nmain :: IO ()\nmain = pure ()\n";

#[test]
fn adr0221_a1_errors_name_the_place() {
    let cases: &[(&str, (usize, usize), &str)] = &[
        // Expressions.
        (
            r"data N = N
a = print N",
            (2, 5),
            "no instance for 'Show N'",
        ),
        (
            r"data N = N
a x = show (id x) ++ show N",
            (2, 22),
            "no instance for",
        ),
        ("a = True + True", (1, 10), "no instance for 'Num Bool'"),
        (
            r"data N = N
a = [N] == [N]",
            (2, 9),
            "no instance for",
        ),
        (
            r"data N = N
a = (N <)",
            (2, 6),
            "no instance for",
        ),
        (
            r"data N = N
a = (< N)",
            (2, 6),
            "no instance for",
        ),
        ("a = 1 : [True]", (1, 5), "no instance for"),
        (
            r"a = True &&
  2.5",
            (2, 3),
            "no instance for",
        ),
        (
            r"data N = N
a = [-N]",
            (2, 6),
            "no instance for",
        ),
        (
            r"data N = N
a = [N
  ..]",
            (2, 5),
            "no instance for",
        ),
        (
            r"newtype M a = M a
a = do
  x <- M True
  M x",
            (3, 3),
            "no instance for",
        ),
        (
            r"newtype M a = M a
a :: M ()
a = do { let { x = M () }; x; x }",
            (3, 28),
            "no instance for",
        ),
        // Patterns.
        (
            "a = case True of { 3 -> False }",
            (1, 20),
            "no instance for",
        ),
        (
            r"a (-1) = True
a x = not x",
            (1, 4),
            "no instance for",
        ),
        (
            r"data N = N
data R = R { fa :: Int -> Int }
b = let fa = N in print fa",
            (3, 19),
            "no instance for",
        ),
        // Assumptions, ambiguous types and overlapping instances.
        (
            r"a :: a -> String
a x = show x",
            (2, 7),
            "could not deduce 'Show",
        ),
        ("a = show []", (1, 5), "ambiguous type variable"),
        (
            r#"a = show (read "1")"#,
            (1, 5),
            "ambiguous type variable: cannot choose an instance for",
        ),
        (
            r"class V a b where v :: a -> b
a x = show (v x)",
            (2, 1),
            "ambiguous type variable: the type of 'a'",
        ),
        (
            r"a :: Show b => Int -> Int
a x = x",
            (1, 6),
            "ambiguous type variable: the type of 'a'",
        ),
        (
            r"class V a where
  v :: a -> a
  w :: Show b => a -> a",
            (3, 3),
            "ambiguous type variable: the type of 'w'",
        ),
        (
            r#"class O a where o :: a -> Int
instance O [a] where o _ = 1
instance O [Char] where o _ = 2
a = 1 + o "x""#,
            (4, 9),
            "overlapping instances for",
        ),
        (
            r"class L a where l :: a -> Int
instance L [a] => L a where l _ = 3
a = 2 * l True",
            (3, 9),
            "solving 'Main.L Bool' goes deeper than 200",
        ),
        // Derived and written instances.
        (
            r"data N = N
data D = D N
  deriving (Eq,
            Show)
instance Eq N",
            (4, 13),
            "no instance for",
        ),
        (
            r"data N = N
newtype W = W N deriving (Eq)",
            (2, 27),
            "no instance for",
        ),
        (
            r"data N = N
instance
  Ord N",
            (3, 3),
            "no instance for 'Eq N'",
        ),
        (
            r"data N = N
class Show a => J a
instance Eq a => J [a]",
            (3, 10),
            "could not deduce",
        ),
        (
            r#"data N = N
class K a where k :: a -> String
instance K N where
  k v = "a" ++ show v"#,
            (4, 16),
            "no instance for",
        ),
        (
            r"data N = N
class K a where
  k :: a -> String
  k v = show v",
            (4, 9),
            "could not deduce",
        ),
        // Constructors with a context (ADR 0183).
        (
            r"data N = N
data E = forall a. Show a => E a
a = [E N]",
            (3, 6),
            "no instance for 'Show N'",
        ),
        (
            r"data N = N
data E = forall a. Show a => E { e :: a }
a = [E { e = N }]",
            (3, 6),
            "no instance for 'Show N'",
        ),
        (
            r"data E = forall a. Show a => E a
a (E x) = x == x",
            (2, 13),
            "could not deduce 'Eq",
        ),
        (
            r"data E = E
  | forall a. Show a => F Int",
            (2, 5),
            "ambiguous type variable: the type of 'F'",
        ),
        (
            r"data E where
  E :: E
  F, G :: Show a => Int -> E",
            (3, 3),
            "ambiguous type variable: the type of 'F'",
        ),
        // The first of several errors in the source.
        (
            r"data N = N
a = (f, g) where
  g = show N
  f = N == N",
            (3, 7),
            "no instance for 'Show N'",
        ),
        (
            r"data N = N
a x = let f y = y == N in (show N, f x)",
            (2, 19),
            "no instance for 'Eq N'",
        ),
        (
            r"data N = N
a = (show N, let f y = y == N in f N)",
            (2, 6),
            "no instance for 'Show N'",
        ),
        (
            r#"data N = N
a = [show (read "1"), show N]"#,
            (2, 6),
            "ambiguous type variable",
        ),
        // The number of arguments of a class.
        (
            r"class V a b where v :: a -> b
a = v :: V Int => Int",
            (2, 10),
            "takes 2 type arguments",
        ),
        (
            r"class V a b where v :: a -> b
instance Eq a => V [a] where v = id",
            (2, 18),
            "takes 2 type arguments",
        ),
    ];
    for (decls, (line, column), message) in cases {
        let src = format!("{HEADER}{decls}\n");
        let error = compile_program(&[SourceText::utf8("Main.hs", &src)])
            .err()
            .unwrap_or_default();
        let line = HEADER.lines().count() + line;
        let place = format!("Main.hs:{line}:{column}: ");
        assert!(
            error.starts_with(&place) && error.contains(message),
            "expected {place}{message}\n{src}\n{error}"
        );
    }
}
