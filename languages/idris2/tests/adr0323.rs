//! ADR 0323: the forms of Idris 2 that stand for others. The expected texts are the output of
//! Idris 2 0.8.0 (Chez Scheme).

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

#[test]
fn adr0323_i1_rewritten_forms_run_as_in_idris() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

%ambiguity_depth 12

export prefix 5 |~
export prefix 10 @@@

(|~) : Integer -> Integer
(|~) x = x * 2

(@@@) : Integer -> Integer
(@@@) x = x + 100

act : String -> Integer -> IO Integer
act s n = do
  putStrLn s
  pure n

record R where
  constructor MkR
  inner : Integer

record Q where
  constructor MkQ
  r : R

both : (a -> b -> c) -> a -> b -> c
both f x y = f x y

three : Integer -> Integer -> (Integer, Integer, Integer)
three = (, 2, )

each : (Integer -> IO Integer) -> List Integer -> IO (List Integer)
each f [] = pure []
each f (x :: xs) = do
  y <- f x
  ys <- each f xs
  pure (y :: ys)

choose : Bool -> IO ()
choose c = if c then printLn !(act "then" 3) else printLn 0

nested : Integer -> IO Integer
nested n = pure (!(act "outer" !(act "inner" n)) + 1)

half : Integer -> Maybe Integer
half n = if n `mod` 2 == 0 then Just (n `div` 2) else Nothing

quarter : Integer -> Maybe Integer
quarter n = half !(half n)

letBang : IO Integer
letBang =
  let a = !(act "la" 1)
      b = !(act "lb" (a + 1))
   in pure (a * 10 + b)

pairs : List (Integer, Integer)
pairs = [(x, y) | x <- [1..3], y <- [x..3], x + y /= 4]

named : List Integer
named = [z | (x, y) <- pairs, let z = x * y, z > 2]

main : IO ()
main = do
  printLn (!(act "a" 1) + !(act "b" 2))
  choose False
  choose True
  printLn !(nested 4)
  printLn (quarter 12, quarter 6, quarter 3)
  printLn !letBang
  let p = !(act "p" 5)
      q = !(act "q" (p + 1))
  printLn (p, q)
  x <- act "bind" (!(act "arg" 7) + 1)
  printLn x
  ys <- each (\x => pure (x + !(act "l" x))) [1, 2]
  printLn ys
  case Just 9 of
    Just a => printLn !(act "case" a)
    Nothing => pure ()
  printLn [1..5]
  printLn [5..1]
  printLn [1,3..8]
  printLn [5,3..0]
  printLn [3..3]
  printLn [2,2..2]
  printLn [1,1..2]
  printLn (the (List Nat) [3..0], the (List Nat) [0,2..7], the (List Nat) [9,6..1])
  printLn (the (List Int) [-3..3], the (List Bits8) [250..255], ['a'..'e'], ['a','c'..'i'])
  printLn [x * y | x <- [1,2], y <- [3,4], x * y > 3]
  printLn pairs
  printLn named
  printLn (the (Maybe Integer) [x + 1 | x <- Just 4, x > 3], the (Maybe Integer) [x + 1 | x <- Just 2, x > 3])
  printLn [| Just 1 + Just 2 |]
  printLn [| (+) (Just 1) (Just 2) |]
  printLn [| [1, 2] * [10, 20] |]
  printLn [| MkPair (Just 1) (Just "x") |]
  printLn [| (Just 1, Just 'c') |]
  printLn [| negate (Just 5) |]
  printLn (|~ 3 + 4)
  printLn (1 + |~ 3 + 4)
  printLn (@@@ 3 * 2, 2 * @@@ 3, - @@@ 3, |~ - 3 + 1)
  printLn (map (, 9) [1])
  printLn (map (9, ) [1])
  printLn (both (,) 1 "b")
  printLn (three 1 3)
  printLn (map (.r.inner) (the (List Q) [MkQ (MkR 5)]))
  printLn (map (|~) [1, 2])
"####,
        ),
        r####"a
b
3
0
then
3
inner
outer
5
(Just 3, (Nothing, Nothing))
la
lb
12
p
q
(5, 6)
arg
bind
8
l
l
[2, 4]
case
9
[1, 2, 3, 4, 5]
[5, 4, 3, 2, 1]
[1, 3, 5, 7]
[5, 3, 1]
[3]
[2]
[]
([3, 2, 1, 0], ([0, 2, 4, 6], [9, 6, 3]))
([-3, -2, -1, 0, 1, 2, 3], ([250, 251, 252, 253, 254, 255], (['a', 'b', 'c', 'd', 'e'], ['a', 'c', 'e', 'g', 'i'])))
[4, 6, 8]
[(1, 1), (1, 2), (2, 3), (3, 3)]
[6, 9]
(Just 5, Nothing)
Just 3
Just 3
[10, 20, 20, 40]
Just (1, "x")
Just (1, 'c')
Just (-5)
14
15
(206, (206, (-103, -4)))
[(1, 9)]
[(9, 1)]
(1, "b")
(1, (2, 3))
[5]
[2, 4]
"####,
    );
}

#[test]
fn adr0323_i1_bang_binds_in_the_innermost_scope() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.String

%ambiguity_depth 12

plain : List Integer
plain = Prelude.do
  x <- [1, 2]
  y <- [10, 20]
  pure (x + y)

g : (Integer -> Maybe Integer) -> Maybe Integer
g f = Just (!(f 3) + !(f 4))

inLambda : Maybe (List Integer)
inLambda = Just (map (\x => x + 1) !(Just [1, 2]))

caseBang : Maybe Integer -> Maybe Integer
caseBang m = case !m of
  0 => Nothing
  n => Just (n + !(Just 1))

ifBang : Maybe Bool -> Maybe Integer
ifBang m = if !m then Just !(Just 1) else Nothing

interp : IO ()
interp = putStrLn "<\{!(pure "in")}>"

whereBang : Maybe Integer
whereBang = go !(Just 3)
  where
    go : Integer -> Maybe Integer
    go n = Just (n * !(Just 2))

main : IO ()
main = do
  printLn plain
  printLn (g Just, g (const Nothing))
  printLn inLambda
  printLn (caseBang (Just 0), caseBang (Just 5), caseBang Nothing)
  printLn (ifBang (Just True), ifBang (Just False), ifBang Nothing)
  interp
  printLn whereBang
  let f = \x => [x..x + 2]
  printLn (f 1, f 5)
  printLn $ the (List (Integer, Integer, Integer)) [(x, y, z) | z <- [1..13], y <- [1..z], x <- [1..y], x * x + y * y == z * z]

  n <- pure (Prelude.String.length !(pure "four"))
  printLn n
  if !(pure True) then putStrLn "t" else putStrLn "f"
  let g : Integer -> IO Integer
      g x = pure (x + !(pure 1))
  printLn !(g 1)
  x : Int8 <- pure 200
  printLn x
  printLn (map (\(x, y) => x + y) (the (List (Integer, Integer)) [(a, b) | a <- [1, 2], b <- [a..2]]))
"####,
        ),
        r####"[11, 21, 12, 22]
(Just 7, Nothing)
Just [2, 3]
(Nothing, (Just 6, Nothing))
(Just 1, (Nothing, Nothing))
<in>
Just 6
([1, 2, 3], [5, 6, 7])
[(3, (4, 5)), (6, (8, 10)), (5, (12, 13))]
4
t
2
-56
[2, 3, 4]
"####,
    );
}

#[test]
fn adr0323_i1_qualified_do_and_idiom_use_their_namespace() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.String

%ambiguity_depth 12

export infixr 7 +++

(+++) : List a -> List a -> List a
(+++) [] ys = ys
(+++) (x :: xs) ys = x :: (xs +++ ys)

namespace Tok
  export
  pure : a -> List a
  pure x = [x, x]

  export
  (<*>) : List (a -> b) -> List a -> List b
  (<*>) (f :: fs) (x :: xs) = f x :: (fs <*> xs)
  (<*>) _ _ = []

namespace Log
  public export
  data Log : Type -> Type where
    MkLog : List String -> a -> Log a

  export
  (>>=) : Log a -> (a -> Log b) -> Log b
  (>>=) (MkLog w x) f = case f x of
    MkLog v y => MkLog (w +++ v) y

  export
  (>>) : Log () -> Log b -> Log b
  (>>) (MkLog w _) (MkLog v y) = MkLog (w +++ ["then"] +++ v) y

  export
  pure : a -> Log a
  pure x = MkLog ["pure"] x

  export
  (<*>) : Log (a -> b) -> Log a -> Log b
  (<*>) (MkLog w f) (MkLog v x) = MkLog (w +++ ["ap"] +++ v) (f x)

  export
  guard : Bool -> Log ()
  guard b = MkLog [if b then "yes" else "no"] ()

tell : String -> a -> Log a
tell s x = MkLog [s] x

run : Show a => Log a -> IO ()
run (MkLog w x) = printLn (w, x)

prog : Log Integer
prog = Log.do
  x <- tell "x" 1
  tell "u" ()
  let y = !(tell "y" 5) + x
  (a, b) <- tell "ab" (3, 4)
  z : Integer <- [| tell "i" 10 + tell "j" 20 |]
  k <- [m * 2 | m <- tell "m" 6, m > 3]
  Log.pure (x + y + a * b + z + k)


main : IO ()
main = do
  printLn (Tok.[| [1, 2] + [3, 4] |])
  printLn (the (List Integer) Tok.[| (+) [1, 2] [3, 4] |])
  run prog
"####,
        ),
        r####"[4, 6]
[4, 6]
(["x", "u", "then", "y", "ab", "pure", "ap", "i", "ap", "j", "m", "yes", "then", "pure", "pure"], 61)
"####,
    );
}

#[test]
fn adr0323_i1_errors_are_at_the_written_form() {
    for (body, message) in [
        (
            "printLn [\"a\"..\"b\"]",
            "4:16: no implementation of `Range` for `String`",
        ),
        (
            "printLn (map (.nothing) [1])",
            "4:21: cannot determine the type for `nothing`",
        ),
    ] {
        let src = format!("module Main\n\nmain : IO ()\nmain = {body}\n");
        let error = compile_program(&FRONTEND, &[(Path::new("Main.idr"), &src)])
            .err()
            .unwrap_or_else(|| panic!("compiled: {src}"));
        assert!(error.contains(message), "want `{message}`, got `{error}`");
    }
}

#[test]
fn adr0323_i1_a_range_without_an_end_stops_where_it_runs() {
    let src = "module Main\n\nf : Integer -> Integer\nf n = case [n..] of\n  _ => n\n\nmain : IO ()\nmain = do\n  putStrLn \"start\"\n  printLn (f 1)\n";
    assert_e2e_stops_after(
        &compile(src),
        "start\n`rangeFrom` has no lowering: `Stream` is not supported\n",
    );
}

#[test]
fn adr0323_i2_dependent_pairs_run_as_in_idris() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Vect

%ambiguity_depth 12

rep : (n : Nat) -> a -> Vect n a
rep Z _ = []
rep (S k) x = x :: rep k x

build : Nat -> (n : Nat ** Vect n Integer)
build n = (n ** rep n 7)

total1 : (n : Nat ** Vect n Integer) -> Integer
total1 (_ ** []) = 0
total1 (S k ** x :: xs) = x + total1 (k ** xs)

nested : (a : Nat ** (b : Nat ** Vect (a + b) Integer))
nested = (1 ** (2 ** [1, 2, 3]))

nested2 : (a : Nat ** b : Nat ** Vect (a + b) Integer)
nested2 = (1 ** 2 ** [4, 5, 6])

data Tag = I | B

Val : Tag -> Type
Val I = Integer
Val B = Bool

shown : (t : Tag ** Val t) -> String
shown (I ** n) = show (n + 1)
shown (B ** b) = show (not b)

collect : List a -> (n ** Vect n a)
collect [] = (0 ** [])
collect (x :: xs) = let (n ** ys) = collect xs in (S n ** x :: ys)

explicit : DPair Nat (\n => Vect n Integer)
explicit = MkDPair 2 [8, 9]

items : Vect n a -> List a
items [] = []
items (x :: xs) = x :: items xs

swap3 : (a : Nat ** b : Nat ** Vect (a + b) Integer) -> (Nat, Nat, List Integer)
swap3 (a ** b ** v) = (b, a, items v)

sizes : List (n : Nat ** Vect n Integer) -> List Nat
sizes ps = map fst ps

huge : (n : Integer ** Bool)
huge = (100000000000000000000 ** True)

main : IO ()
main = do
  printLn (fst (the (n : Nat ** Vect n Integer) (2 ** rep 2 7)))
  printLn (items (snd (build 2)))
  printLn (build 3).fst
  printLn (items (build 3).snd)
  printLn (total1 (build 4))
  let (a ** b ** v) = nested
  printLn (a, b, items v)
  printLn (swap3 nested2)
  putStrLn (shown (I ** 41))
  putStrLn (shown (B ** True))
  let (n ** ys) = collect ['a', 'b', 'c']
  printLn (n, items ys)
  printLn (fst explicit, items (snd explicit))
  printLn (sizes [build 1, build 5, (0 ** [])])
  printLn (fst huge + 1, snd huge)
  case build 1 of
    (S k ** (y :: _)) => printLn (k, y)
    (Z ** _) => printLn "none"
  (m ** w) <- pure (build 2)
  printLn (m, items w)
  printLn (map (\(k ** z) => (k, total1 (k ** z))) (the (List (n : Nat ** Vect n Integer)) [build 1, build 2]))
"####,
        ),
        r####"2
[7, 7]
3
[7, 7, 7]
28
(1, (2, [1, 2, 3]))
(2, (1, [4, 5, 6]))
42
False
(3, ['a', 'b', 'c'])
(2, [8, 9])
[1, 5, 0]
(100000000000000000001, True)
(0, 7)
(2, [7, 7])
[(1, 7), (2, 14)]
"####,
    );
}

#[test]
fn adr0323_i2_the_parts_of_a_pair_have_the_types_of_the_pair() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Vect

items : Vect n a -> List a
items [] = []
items (x :: xs) = x :: items xs

small : List (n : Int8 ** Bits8)
small = [(200 ** 300), (1 ** 2)]

wrapped : Maybe (n : Int ** (Double, Bits16))
wrapped = Just (3 ** (1, 65537))

family : DPair a p -> DPair a p
family (x ** y) = (x ** y)

onSecond : ({0 x : a} -> p x -> q x) -> DPair a p -> DPair a q
onSecond f (x ** y) = (x ** f y)

pairUp : (x : a) -> p x -> DPair a p
pairUp x y = (x ** y)

record Box where
  constructor MkBox
  size : Nat
  content : (n : Nat ** Vect n Integer)

data Shape = Sq (n : Integer ** Bits8) | None

area : Shape -> Integer
area (Sq (n ** w)) = n * cast w
area None = 0

Sized : Type -> Type
Sized a = (n : Nat ** Vect n a)

single : a -> Sized a
single x = (1 ** [x])

act : String -> Integer -> IO Integer
act s n = do
  putStrLn s
  pure n

anyOf : (Either (n : Nat ** Vect n Integer) Integer) -> Integer
anyOf (Left (S (S k) ** (x :: y :: _))) = x + y
anyOf (Left (_ ** _)) = -1
anyOf (Right n) = n

part : (Nat, (n : Nat ** Bool)) -> Bool
part (_, p) = snd p

main : IO ()
main = do
  printLn (map (\(n ** b) => (n, b)) small)
  printLn (map fst small, map snd small)
  case wrapped of
    Just (n ** (d, b)) => printLn (n, d, b)
    Nothing => pure ()
  printLn (fst (family (the (n : Nat ** Bool) (4 ** True))))
  printLn (fst (pairUp {p = \_ => Bool} 2 True))
  let b = MkBox 1 (3 ** [1, 2, 3])
  printLn (b.size + b.content.fst, items b.content.snd)
  printLn (area (Sq (5 ** 257)), area None)
  printLn (items (snd (single 'x')))
  p <- pure (the (n : Integer ** Integer) (!(act "x" 1) ** !(act "y" 2)))
  printLn (p.fst - p.snd)
  printLn (anyOf (Left (3 ** [4, 5, 6])), anyOf (Left (1 ** [4])), anyOf (Right 9))
  printLn (part (3, (0 ** False)))
  let (x ** y) = the (n : Integer ** String) (7 ** "seven")
      q : (n : Bits8 ** Bits8) = (300 ** 1)
  putStrLn (show x ++ y ++ show q.fst)
  let first : DPair Nat (\n => Vect n Integer) -> Nat
      first = fst
  printLn (first (6 ** [1, 2, 3, 4, 5, 6]))
  printLn (fst (1, 2), snd (1, 2), (fst . snd) (1, (2, 3)))
"####,
        ),
        r####"[(-56, 44), (1, 2)]
([-56, 1], [44, 2])
(3, (1.0, 1))
4
2
(4, [1, 2, 3])
(5, 0)
['x']
x
y
-1
(9, (-1, 9))
False
7seven44
6
(1, (2, 2))
"####,
    );
}

#[test]
fn adr0323_i2_a_part_of_another_type_is_an_error() {
    for (ty, value, message) in [
        (
            "(n : Nat ** Bool)",
            "(1 ** 'c')",
            "4:8: type mismatch: expected `Bool`, found `Char`",
        ),
        (
            "(n : Nat ** Bool)",
            "('c' ** True)",
            "4:8: type mismatch: expected `Nat`, found `Char`",
        ),
        (
            "(Nat, Bool)",
            "(1 ** True)",
            "4:8: type mismatch: expected `Pair Nat Bool`",
        ),
        (
            "(n : Nat ** Bool)",
            "(1, True)",
            "4:7: type mismatch: expected `DPair Nat Bool`",
        ),
    ] {
        let src =
            format!("module Main\n\nbad : {ty}\nbad = {value}\n\nmain : IO ()\nmain = pure ()\n");
        let error = compile_program(&FRONTEND, &[(Path::new("Main.idr"), &src)])
            .err()
            .unwrap_or_else(|| panic!("compiled: {src}"));
        assert!(error.contains(message), "want `{message}`, got `{error}`");
    }
}
