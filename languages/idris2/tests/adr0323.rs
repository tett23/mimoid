//! ADR 0323: the forms of Idris 2 that stand for others. The expected texts are the output of
//! Idris 2 0.8.0 (Chez Scheme).

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_wasm_and_native, assert_e2e_without_and_with_optimization,
};
use std::path::{Path, PathBuf};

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
fn adr0323_i2_lazy_values_in_pairs_and_rewritten_forms() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

orL : List (Lazy Bool) -> Bool
orL [] = False
orL (x :: xs) = x || orL xs

pick : Nat -> Lazy Nat -> Lazy Nat -> Nat
pick n a b with (n)
  _ | Z = a
  _ | S k = b

partial
boom : Nat -> Nat
boom n = if n > 100 then 0 else prim__crash _ "boom"

sel : (b : Bool ** Lazy Nat) -> Nat
sel (True ** x) = x
sel (False ** _) = 7

sq : Lazy (Maybe Nat) -> Maybe Nat
sq m = [| (+) m (Just 1) |]

bang : Lazy (Maybe Nat) -> Maybe Nat
bang m = do
  let v = !m
  pure (v * 2)

laz : (b : Bool) -> (b : Bool ** Lazy Nat)
laz b = (b ** case b of
                True => 8
                False => boom 1)

nest : (a : Nat ** b : Lazy Nat ** Nat)
nest = (1 ** boom 1 ** 3)

third : (a : Nat ** b : Lazy Nat ** Nat) -> Nat
third (a ** _ ** c) = a + c

frc : Lazy Nat -> (n : Nat ** List Nat)
frc x = (x ** [x])

partial
main : IO ()
main = do
  printLn (pick 0 5 (boom 1))
  printLn (pick 3 (boom 1) 6)
  printLn (sel (True ** 4))
  printLn (sel (False ** boom 1))
  printLn (sel (laz True))
  printLn (sel (laz False))
  printLn (third nest)
  printLn (fst (frc 5))
  printLn (sq (Just 3))
  printLn (bang (Just 3))
  printLn (orL [False, x > 3, True] )
  printLn [ y | y <- [1..5], y > 2, y > 3 ]
  printLn ((-3) `max` negate 4)
 where x : Nat
       x = 4
"####,
        ),
        "5\n\
         6\n\
         4\n\
         7\n\
         8\n\
         7\n\
         4\n\
         5\n\
         Just 4\n\
         Just 6\n\
         True\n\
         [4, 5]\n\
         -3\n",
    );
}

#[test]
fn adr0323_i2_a_part_of_another_type_is_an_error() {
    for (ty, value, message) in [
        (
            "(n : Nat ** Bool)",
            "(1 ** 'c')",
            "4:13: type mismatch: expected `Bool`, found `Char`",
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

#[test]
fn adr0323_i3_with_calls_a_function_of_its_clauses() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Vect

%ambiguity_depth 12

two : Integer -> Integer -> Integer
two a b with (a > b) | (b > 0)
  _ | True | True = 1
  _ | True | False = 2
  _ | False | _ = 3

loop : Nat -> Integer -> Integer
loop n acc with (n)
  loop n acc | Z = acc
  loop n acc | S k = loop k (acc + 2) | k

search : Integer -> List Integer -> String
search k [] = "none"
search k (x :: xs) with (x == k)
  search k (k' :: xs) | True = "found before " ++ show xs
  _ | False with (xs)
    _ | [] = "last " ++ show x
    _ | (y :: _) = show y ++ " " ++ search k xs

nested : Bool -> Integer -> Integer
nested b n with (b)
  nested b n | c with (n + 1)
    nested b 0 | True | 1 = 100
    nested b n | True | m = m * 10
    _ | m = m - 1

proved : (n : Nat) -> String
proved n with (n) proof p
  _ | Z = "zero"
  _ | S k = case p of Refl => "above " ++ show k

T : Bool -> Type
T True = Integer
T False = String

zeroN : Nat -> Bool
zeroN Z = True
zeroN (S _) = False

val : (n : Nat) -> T (zeroN n)
val n with (zeroN n)
  _ | True = 5
  _ | False = "text"

onVar : (b : Bool) -> T b -> String
onVar b x with (b)
  onVar b x | True = "int"
  onVar b x | False = "str"

infixl 6 <+->

(<+->) : Integer -> Integer -> Integer
x <+-> y with (x < y)
  x <+-> y | True = y - x
  _ | False = x - y

evens : Vect n Integer -> (m ** Vect m Integer)
evens [] = (0 ** [])
evens (x :: xs) with (evens xs)
  _ | (m ** ys) = if x `mod` 2 == 0 then (S m ** x :: ys) else (m ** ys)

items : Vect n a -> List a
items [] = []
items (x :: xs) = x :: items xs

interface Name a where
  name : a -> String

Name Bool where
  name b with (b)
    _ | True = "yes"
    _ | False = "no"

inside : Integer -> Integer
inside z = go z 3
  where
    go : Integer -> Integer -> Integer
    go x n with (n > 0)
      go x n | True = go (x + z) (n - 1)
      go x n | False = x

poly : Show a => Eq a => a -> a -> String
poly x y with (x == y)
  _ | True = show x ++ "="
  _ | False = show x ++ "/" ++ show y

bytes : Bits8 -> Bits8 -> Bits8
bytes a b with (a + b)
  _ | 0 = 255
  _ | s = s + 250

banged : Integer -> Maybe Integer
banged n with (n * 2)
  _ | m = Just (!(Just m) + 1)

main : IO ()
main = do
  printLn (two 3 1, two 3 0, two 1 3)
  printLn (loop 4 1)
  putStrLn (search 3 [1, 2, 3, 4])
  putStrLn (search 9 [1, 2])
  printLn (nested True 0, nested True 4, nested False 4)
  putStrLn (proved 0 ++ " " ++ proved 3)
  printLn (the Integer (val 0))
  putStrLn (val 3)
  putStrLn (onVar True 3 ++ onVar False "x")
  printLn (3 <+-> 5, 5 <+-> 3)
  printLn (items (snd (evens [1, 2, 3, 4, 6])))
  putStrLn (name True ++ name False)
  printLn (inside 5)
  putStrLn (poly 1 1 ++ poly 'a' 'b')
  printLn (bytes 200 56, bytes 5 5)
  printLn (banged 4)
"####,
        ),
        r####"(1, (2, 3))
9
2 3 found before [4]
2 last 2
(100, (50, 4))
zero above 2
5
text
intstr
(2, 2)
[2, 4, 6]
yesno
20
1='a'/'b'
(255, 4)
Just 9
"####,
    );
}

#[test]
fn adr0323_i3_a_view_decides_the_arguments() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

%ambiguity_depth 12

data View : List a -> Type where
  Empty : View []
  Snoc : (x : a) -> (xs : List a) -> View xs -> View (xs ++ [x])

add : List a -> a -> List a
add [] y = [y]
add (x :: xs) y = x :: add xs y

view : (xs : List a) -> View xs
view xs = help [] Empty xs
  where
    help : (ys : List a) -> View ys -> (zs : List a) -> View (ys ++ zs)
    help ys v [] = believe_me v
    help ys v (z :: zs) = believe_me (help (add ys z) (believe_me (Snoc z ys v)) zs)

backwards : List a -> List a
backwards xs with (view xs)
  backwards [] | Empty = []
  backwards (ys ++ [y]) | Snoc y ys rec = y :: backwards ys | rec

lastPlus : List Bits8 -> Bits8
lastPlus xs with (view xs)
  lastPlus [] | Empty = 0
  lastPlus (ys ++ [y]) | Snoc y ys _ = y + 250

total1 : List Integer -> Integer
total1 xs with (length xs)
  total1 [] | _ = 0
  total1 (x :: xs) | S k = x + (total1 xs | k)
  total1 (x :: xs) | Z = 0

main : IO ()
main = do
  printLn (backwards [1, 2, 3])
  printLn (backwards (unpack "abc"))
  printLn (lastPlus [1, 2, 9])
  printLn (total1 [3, 4, 5])
"####,
        ),
        r####"[3, 2, 1]
['c', 'b', 'a']
3
12
"####,
    );
}

#[test]
fn adr0323_i3_the_type_of_the_value_chooses_the_constructor() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

%ambiguity_depth 12

data A = Mk Integer | Other

namespace Second
  public export
  data B = Mk String | Rest

namespace Third
  public export
  data C = Other | Rest

namespace L
  export
  size : A -> Integer -> Integer
  size (Mk n) k = n + k
  size Other k = k

namespace R
  export
  size : B -> Integer -> Integer
  size (Mk _) k = k * 100
  size Rest k = k * 10

f : B -> String
f (Mk s) = s
f Rest = "rest"

g : A -> Integer
g (Mk n) = n
g Other = 0

h : C -> Maybe B -> String
h c m with (c)
  h c (Just (Mk s)) | Rest = s
  h c m | Other = "other"
  _ | Rest = "none"

main : IO ()
main = do
  putStrLn (f (Second.Mk "a") ++ f Second.Rest)
  printLn (g (Main.Mk 3) + g Main.Other)
  putStrLn (h Third.Rest (Just (Second.Mk "x")) ++ h Third.Other Nothing ++ h Third.Rest Nothing)
  printLn (size (Main.Mk 3) 4, size (Second.Mk "") 5, size Second.Rest 6)
"####,
        ),
        r####"arest
3
xothernone
(7, (500, 60))
"####,
    );
}

#[test]
fn adr0323_i3_values_are_found_once_and_no_clause_after_the_with_is_tried() {
    let src = "module Main

noisy : String -> Integer -> Integer
noisy s n = unsafePerformIO (do putStrLn s; pure n)

once : Integer -> Integer
once n with (noisy \"first\" n) | (noisy \"second\" (n + 1))
  _ | 0 | _ = 0
  _ | a | 3 = a
  once n | a | b with (noisy \"third\" (a + b))
    _ | c = a + b + c

partial
gap : Integer -> Bool -> Integer
gap n b with (n > 3)
  gap n True | True = 1
  gap 9 False | _ = 2
gap n b = 5

partial
main : IO ()
main = do
  printLn (once 5)
  printLn (gap 4 True)
  printLn (gap 9 False)
  printLn (gap 1 True)
";
    assert_e2e_stops_after(&compile(src), "first\nsecond\nthird\n22\n1\n2\n");
}

#[test]
fn adr0323_i3_a_value_after_a_bar_needs_the_with_around_it() {
    let src = "module Main\n\nf : Integer -> Integer\nf x = 1\n\nmain : IO ()\nmain = printLn (f 1 | 2)\n";
    let error = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect_err("an error");
    assert!(
        error.contains("7:17: `f … | …` is outside of a `with` of `f`"),
        "{error}"
    );
}

#[test]
fn adr0323_i3_a_type_argument_that_no_type_shows_is_not_integer() {
    let src = "module Main

data View : List a -> Type where
  Snoc : (x : a) -> (xs : List a) -> View xs

f : (xs : List Bits8) -> View xs -> Bits8
f _ (Snoc y ys) = y + 250

main : IO ()
main = printLn (f [] (Snoc 9 []))
";
    let error = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect_err("an error");
    assert!(
        error.contains("10:28: cannot determine the type for `9`"),
        "{error}"
    );
}

#[test]
fn adr0323_i4_arguments_show_the_value_of_an_underscore() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Vect

%ambiguity_depth 12

implicitN : (n : Nat) -> Vect n Integer -> Nat
implicitN n _ = n

both : (n : Nat) -> Vect n Integer -> Vect n Bool -> Nat
both n xs _ = implicitN _ xs + n

nested : (n : Nat) -> Vect n Integer -> Nat
nested m xs = implicitN _ xs * 10

erased : (0 n : Nat) -> Vect n Integer -> Integer
erased _ [] = 0
erased _ (x :: _) = x

typed : (a : Type) -> Show a => a -> String
typed _ x = show x

proof1 : (n : Nat) -> (n = n) -> Nat
proof1 n Refl = n + 1

record Token where
  constructor MkToken
  code : Integer




code2 : Token -> Integer
code2 t = t.code

viaSearch : Token -> Integer -> Integer
viaSearch t n = code2 %search + n

showIt : Show a => a -> String
showIt x = show @{%search} x

main : IO ()
main = do
  printLn (implicitN _ [1, 2, 3])
  printLn (both 2 [5, 6] [True, False])
  printLn (nested 2 [1, 2])
  printLn (erased _ [7, 8])
  putStrLn (typed _ True ++ typed _ 'x')
  printLn (proof1 3 Refl)
  printLn (viaSearch (MkToken 40) 2)
  putStrLn (showIt 5)
"####,
        ),
        r####"3
4
20
7
True'x'
4
42
5
"####,
    );
}

#[test]
fn adr0323_i4_clauses_and_case_alternatives_show_the_value() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Vect

implicitN : (n : Nat) -> Vect n Integer -> Nat
implicitN n _ = n

-- an inner binding hides the parameter
hides : (n : Nat) -> Vect n Integer -> Nat
hides n xs = let k = 100 in implicitN _ xs + k

inCase : (n : Nat) -> Vect n Integer -> Maybe Nat -> Nat
inCase n xs m = case m of
  Just k => implicitN _ xs + k
  Nothing => implicitN _ xs

inLam : (n : Nat) -> Vect n Integer -> Integer -> Nat
inLam n xs = \z => implicitN _ xs

tail1 : (n : Nat) -> Vect n Integer -> Nat
tail1 (S k) (x :: xs) = implicitN _ xs
tail1 Z [] = 0

data CmpN : Nat -> Nat -> Type where
  LT1 : (y : Nat) -> CmpN x (x + S y)
  EQ1 : CmpN x x
  GT1 : (x : Nat) -> CmpN (y + S x) y

cmpN : (x, y : Nat) -> CmpN x y
cmpN Z Z = EQ1
cmpN Z (S k) = LT1 k
cmpN (S k) Z = GT1 k
cmpN (S x) (S y) with (cmpN x y)
  cmpN (S x) (S (x + S k)) | LT1 k = LT1 k
  cmpN (S x) (S x) | EQ1 = EQ1
  cmpN (S (y + S k)) (S y) | GT1 k = GT1 k

showCmp : CmpN a b -> String
showCmp (LT1 y) = "LT " ++ show y
showCmp EQ1 = "EQ"
showCmp (GT1 x) = "GT " ++ show x

wrap : Vect n Integer -> (m : Nat ** Vect m Integer)
wrap xs = (_ ** 9 :: 8 :: [7])

main : IO ()
main = do
  printLn (hides 2 [5, 6])
  printLn (inCase 2 [5, 6] (Just 5))
  printLn (inCase 2 [5, 6] Nothing)
  printLn (inLam 2 [5, 6] 1)
  printLn (tail1 3 [1, 2, 3])
  putStrLn (showCmp (cmpN 3 7))
  putStrLn (showCmp (cmpN 7 3))
  putStrLn (showCmp (cmpN 4 4))
  putStrLn (showCmp (cmpN 0 4))
  putStrLn (showCmp (cmpN 4 0))
  printLn (fst (wrap [1]))
"####,
        ),
        r####"102
7
2
2
2
LT 3
GT 3
EQ
LT 3
GT 3
3
"####,
    );
}

#[test]
fn adr0323_i4_a_vector_after_a_cons_is_one_shorter() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Vect

len : (n : Nat) -> Vect n Integer -> Nat
len n _ = n

grow : (n : Nat) -> Vect n Integer -> Nat
grow n xs = len _ (1 :: xs)

grow2 : (n : Nat) -> Vect n Integer -> Nat
grow2 n xs = len _ (1 :: 2 :: xs)

shrink : (n : Nat) -> Vect n Integer -> Nat
shrink (S (S k)) (x :: y :: xs) = len _ xs * 100 + len _ (y :: xs) * 10 + len _ (x :: y :: xs)
shrink _ _ = 7

local : (n : Nat) -> Vect n Integer -> Nat
local n xs = let ys = 0 :: xs in len _ (5 :: ys)

inCase : (n : Nat) -> Vect n Integer -> Nat
inCase (S k) xs = case xs of
  (y :: ys) => len _ ys
inCase Z _ = 9

wrap : Integer -> (m : Nat ** Vect m Integer)
wrap x = (_ ** x :: x :: [x])


main : IO ()
main = do
  printLn (len _ (1 :: [2]))
  printLn (len _ (1 :: 2 :: [3, 4]))
  printLn (len _ (1 :: 2 :: Nil))
  printLn (grow 3 [1, 2, 3])
  printLn (grow2 3 [1, 2, 3])
  printLn (shrink 4 [1, 2, 3, 4])
  printLn (shrink 1 [1])
  printLn (local 2 [1, 2])
  printLn (inCase 3 [1, 2, 3])
  printLn (fst (wrap 1))
"####,
        ),
        r####"2
4
2
4
5
234
7
4
2
3
"####,
    );
}

#[test]
fn adr0323_i4_erased_fields_take_no_value() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

record Ex (this : Type -> Type) where
  constructor Ev
  0 fst : Type
  snd : this fst
  count : Integer

make : Maybe Integer -> Ex Maybe
make x = Ev Integer x 4

make2 : Maybe Integer -> Ex Maybe
make2 x = Ev _ x 5

curry1 : (Ex Maybe -> c) -> (0 x : Type) -> Maybe x -> Integer -> c
curry1 f x = \m, n => f (Ev _ m n)

look : Ex Maybe -> Integer
look (Ev _ (Just _) n) = n
look (Ev t Nothing n) = 0 - n

build : ((0 t : Type) -> Maybe t -> Integer -> Ex Maybe) -> Ex Maybe
build f = f Integer (Just 3) 12

data Box : Type -> Type where
  MkBox : (0 n : Nat) -> a -> Box a

unbox : Box a -> a
unbox (MkBox _ x) = x

record Two where
  constructor MkTwo
  0 a : Integer
  b : Integer
  0 c : Integer
  d : Integer

main : IO ()
main = do
  printLn (count (make (Just 3)))
  printLn (count (make2 (Just 3)))
  printLn (look (make (Just 3)))
  printLn (look (make2 Nothing))
  printLn (curry1 look Integer (Just 1) 8)
  printLn (count (build Ev))
  printLn (unbox (MkBox 3 'x'))
  printLn (b (MkTwo 1 2 3 4) * 10 + d (MkTwo 1 2 3 4))
  printLn (d (MkTwo 1 { d = 7 } 2 3))
"####,
        ),
        r####"4
5
4
-5
8
12
'x'
24
7
"####,
    );
}

#[test]
fn adr0323_i4_dictionaries_types_and_visible_variables() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Vect

-- values written twice
len : (n : Nat) -> Vect n Integer -> Nat
len n _ = n

zipped : (n : Nat) -> Vect n Integer -> Vect n Integer -> Nat
zipped n xs ys = len _ xs + len _ ys

same : (x : Nat) -> x = x
same _ = Refl

kinded : (f : Type -> Type) -> Functor f => f Integer -> f Integer
kinded _ x = map (+ 1) x

search2 : Show a => Eq a => a -> a -> String
search2 x y = if (==) @{%search} x y then show @{%search} x else "different"

data Color = Red | Green

name : (c : Color) -> (0 _ : c = Red) -> Integer
name Red _ = 1
name Green _ = 2

ofSearch : Color -> Integer
ofSearch c = pick %search
  where
    pick : Color -> Integer
    pick Red = 10
    pick Green = 20

coerced : Integer -> Integer
coerced x = prim__believe_me _ _ x

main : IO ()
main = do
  printLn (zipped _ [1, 2] [3, 4])
  printLn (kinded _ (Just 3))
  putStrLn (search2 3 3)
  putStrLn (search2 'a' 'b')
  printLn (ofSearch Green)
  printLn (coerced 7)
"####,
        ),
        r####"4
Just 4
3
different
20
7
"####,
    );
}

#[test]
fn adr0323_i4_patterns_show_the_value() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Vect

len : (n : Nat) -> Vect n Integer -> Nat
len n _ = n

data Sized : Type where
  MkSized : (n : Nat) -> Vect n Integer -> Sized

record Rec where
  constructor MkRec
  size : Nat
  items : Vect size Integer

ofSized : Sized -> Nat
ofSized (MkSized n xs) = len _ xs

ofRec : Rec -> Nat
ofRec (MkRec n xs) = len _ xs

ofPair : (n : Nat ** Vect n Integer) -> Nat
ofPair (n ** xs) = len _ xs

caseSized : Sized -> Nat
caseSized s = case s of
  MkSized (S m) (x :: ys) => len _ ys
  MkSized Z [] => 50

letSized : Sized -> Nat
letSized s = let MkSized k ys = s in len _ ys

sized : Vect n Integer -> (m : Nat) -> Vect m Integer -> Sized
sized _ m ys = MkSized _ ys

build : Rec
build = MkRec _ [1, 2, 3, 4]

main : IO ()
main = do
  printLn (ofSized (MkSized _ [1, 2]))
  printLn (ofSized (MkSized 2 [1, 2]))
  printLn (ofRec build)
  printLn (ofPair (_ ** [1, 2, 3]))
  printLn (caseSized (MkSized 2 [1, 2]))
  printLn (letSized (MkSized 2 [1, 2]))
  printLn (ofSized (sized [1] 3 [1, 2, 3]))
"####,
        ),
        r####"2
2
4
3
1
2
3
"####,
    );
}

#[test]
fn adr0323_i4_a_name_stands_for_the_nearest_variable() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Vect

len : (n : Nat) -> Vect n Integer -> Nat
len n _ = n

data Sized : Type where
  MkSized : (n : Nat) -> Vect n Integer -> Sized

-- inner variables hide outer ones of the same name
hidden : (n : Nat) -> Vect n Integer -> Sized -> Nat
hidden n xs (MkSized m ys) = go m ys * 100 + len _ xs
  where
    go : (n : Nat) -> Vect n Integer -> Nat
    go m zs = len _ zs * 10 + len _ xs

swapped : (a : Nat) -> (b : Nat) -> Vect a Integer -> Nat
swapped a b xs with (xs)
  swapped b a _ | ys = len _ ys

caseOuter : (n : Nat) -> Vect n Integer -> Sized -> Nat
caseOuter k xs s = case s of
  MkSized n ys => len _ ys * 10 + len _ xs

lambda : (n : Nat) -> Vect n Integer -> Sized -> Nat
lambda n xs = \(MkSized k ys) => len _ ys * 10 + len _ xs

main : IO ()
main = do
  printLn (hidden 2 [1, 2] (MkSized 3 [1, 2, 3]))
  printLn (swapped 1 5 [1])
  printLn (caseOuter 2 [1, 2] (MkSized 3 [1, 2, 3]))
  printLn (lambda 2 [1, 2] (MkSized 3 [1, 2, 3]))
"####,
        ),
        r####"3202
1
32
32
"####,
    );
}

#[test]
fn adr0323_i4_a_value_that_nothing_decides_is_an_error() {
    let cases = [
        // Nothing shows the value.
        (
            "f : Nat -> Nat\nf n = n + 1\n\nx : Nat\nx = f _\n",
            "7:7",
            "_",
        ),
        // Two variables have the type.
        (
            "f : Integer -> Integer -> Integer\nf a b = %search\n",
            "4:9",
            "%search",
        ),
        // The variable is hidden.
        (
            "data T : Nat -> Type where\n  MkT : (n : Nat) -> T n\n\ng : (n : Nat) -> T n -> Nat\ng n _ = n\n\nf : (n : Nat) -> T n -> Nat -> Nat\nf n t m = case m of\n  n => g _ t\n",
            "11:10",
            "_",
        ),
        // An implicit argument has no value at run time.
        (
            "data T : Nat -> Type where\n  MkT : (n : Nat) -> T n\n\ng : (n : Nat) -> T n -> Nat\ng n _ = n\n\nf : {n : Nat} -> T n -> Nat\nf t = g _ t\n",
            "10:9",
            "_",
        ),
        // The operands of `++` differ in the length.
        (
            "import Data.Vect\n\ng : (n : Nat) -> Vect n Integer -> Nat\ng n _ = n\n\nf : (n : Nat) -> Vect n Integer -> Nat\nf n xs = g _ (xs ++ xs)\n",
            "9:12",
            "_",
        ),
    ];
    for (body, at, form) in cases {
        let src = format!("module Main\n\n{body}\nmain : IO ()\nmain = pure ()\n");
        let error =
            compile_program(&FRONTEND, &[(Path::new("Main.idr"), &src)]).expect_err("an error");
        let want = format!("{at}: cannot determine the value of `{form}`");
        assert!(error.contains(&want), "{src}\n{error}");
    }
}

/// The sources of `Language.Reflection.TT` and `TTImp`, whose constructors a quotation uses.
fn reflection() -> Option<[(PathBuf, String); 2]> {
    let dir = std::env::var_os("IDRIS2_LIBS_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join(".std-libs"),
        PathBuf::from,
    );
    let read = |name: &str| {
        let path = dir.join("base/Language/Reflection").join(name);
        // Git on Windows may write CRLF.
        let src = std::fs::read_to_string(&path).ok()?.replace("\r\n", "\n");
        Some((path, src))
    };
    let files = read("TT.idr").zip(read("TTImp.idr"));
    assert!(
        files.is_some() || std::env::var_os("CI").is_none(),
        "no standard library of Idris 2: run `sh scripts/fetch-lang-libs.sh idris2-std`"
    );
    files.map(|(a, b)| [a, b])
}

/// Runs `main` with the modules of reflection. `printer` tells whether it needs the module that
/// writes every part of a term with its place in the source.
fn assert_quotes(main: &str, printer: bool, expected: &str) {
    let Some(files) = reflection() else {
        return;
    };
    let text = |s: &str| s.replace("\r\n", "\n");
    let main = text(main);
    let print = text(include_str!("quotations/Printer.idr"));
    let mut inputs = vec![(Path::new("Main.idr"), main.as_str())];
    if printer {
        inputs.push((Path::new("Printer.idr"), print.as_str()));
    }
    inputs.extend(files.iter().map(|(p, s)| (p.as_path(), s.as_str())));
    let modules = compile_program(&FRONTEND, &inputs).expect("compile");
    assert_e2e_wasm_and_native(&modules, &text(expected));
}

#[test]
fn adr0323_i5_quoted_expressions_are_those_of_idris() {
    assert_quotes(
        include_str!("quotations/Expressions.idr"),
        true,
        include_str!("quotations/Expressions.expected"),
    );
}

#[test]
fn adr0323_i5_quoted_declarations_are_those_of_idris() {
    assert_quotes(
        include_str!("quotations/Declarations.idr"),
        true,
        include_str!("quotations/Declarations.expected"),
    );
}

#[test]
fn adr0323_i5_unquoted_values_take_their_places() {
    assert_quotes(
        r#"module Main

import Language.Reflection.TT
import Language.Reflection.TTImp

data Own = Just Int | Nothing | UN | MkFC Int

name : TTImp -> String
name (ILam _ _ _ (Just (UN (Basic x))) _ (IVar _ (UN (Basic y)))) = x ++ y
name (IPi _ _ _ Nothing _ _) = "pi"
name (Implicit _ True) = "_"
name _ = "other"

twice : TTImp -> TTImp
twice x = `(g ~x ~x)

size : TTImp -> Int
size (IVar _ _) = 1
size (IApp _ a b) = size a + size b
size _ = 100

app : List TTImp -> TTImp
app [] = `(nil)
app (x :: xs) = `(cons ~x ~(app xs))

main : IO ()
main = do
  putStrLn (name `(\x => y))
  putStrLn (name `(a -> b))
  putStrLn (name `(_))
  printLn (size (twice (twice `(x))))
  printLn (size (app [`(a), `(b), `(1)]))
  printLn `{foo}
  putStrLn "\{show `{(+)}}!"
"#,
        false,
        "xy\npi\n_\n7\n107\nfoo\n+!\n",
    );
}

#[test]
fn adr0323_i5_a_form_that_cannot_be_quoted_is_an_error_at_its_place() {
    for (quotation, place, form) in [
        (r#"`(f "a\{x}")"#, "4:9", "StrLit"),
        ("`(f (M.do { x }))", "4:10", "DoBlock"),
        ("`(g (* a + b))", "4:10", "BracketedExpr"),
        (
            "`[ f : Int; f x with (x) { f x | y = 1 } ]",
            "4:21",
            "ParseRHS",
        ),
        ("`[ interface A where { x : Int } ]", "4:8", "IfaceDecl"),
    ] {
        let src = format!("module Main\n\nmain : IO ()\nq = {quotation}\n");
        let error = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src.as_str())])
            .expect_err("a form that cannot be quoted");
        let expected = format!("Main.idr:{place}: unsupported expression `{form} in a quotation`");
        assert_eq!(error, expected, "{quotation}");
    }
}
