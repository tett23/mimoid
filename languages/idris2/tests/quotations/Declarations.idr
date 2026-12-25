module Main

import Language.Reflection.TT
import Language.Reflection.TTImp
import Printer

q0 : List Decl
q0 = `[ f : Int ]

q1 : List Decl
q1 = `[ f : Int -> a; f x = x ]

q2 : List Decl
q2 = `[ f, g : List a ]

q3 : List Decl
q3 = `[ export f : {0 b : Type} -> a -> b ]

q4 : List Decl
q4 = `[ 1 f : Vect n a -> (m : Nat) -> Vect m b ]

q5 : List Decl
q5 = `[ f Z y = y; f (S k) y = S (f k y) ]

q6 : List Decl
q6 = `[ f x = y where y : Int; y = x ]

q7 : List Decl
q7 = `[ f x = 1; g y = 2; f z = 3 ]

q8 : List Decl
q8 = `[ x + y = f x y ]

q9 : List Decl
q9 = `[ f = \x => x ]

q10 : List Decl
q10 = `[ f _ = 1 ]

q11 : List Decl
q11 = `[ public export total f : Show a => a -> String ]

q12 : List Decl
q12 = `[ data T = A | B Int ]

q13 : List Decl
q13 = `[ data T : Type -> Type where { A : T a; B : a -> T a } ]

q14 : List Decl
q14 = `[ f (x, y) = x ]

q15 : List Decl
q15 = `[ f 1 = 2 ]

q16 : List Decl
q16 = `[ f {n} x = n ]

q17 : List Decl
q17 = `[ data T a n = A (f a) (List b) | B | (:*:) a n ]

q18 : List Decl
q18 = `[ private data T : Type where { A, C : Int -> T } ]

q19 : List Decl
q19 = `[ f : Int; f = case x of { y => y }; g : a -> {b : Type} -> b ]

q20 : List Decl
q20 = `[ f (S n) (x :: xs) = [n, x] ]

q21 : List Decl
q21 = `[ x <+> y = x ]

q22 : List Decl
q22 = `[ f x impossible ]

q23 : List Decl
q23 = `[ f @{x} n@(S _) = x n ]

q24 : List Decl
q24 = `[ %inline export f : (a -> b) => a ]

q25 : List Decl
q25 = `[ f : f a -> (f : b) -> f = f ]

q26 : List Decl
q26 = `[ f : Nat -> Nat; f Z = Z; f (S n) = let { g : Nat; g = f n } in g ]

q27 : List Decl
q27 = `[ covering %noinline %tcinline %macro f : a ]

q28 : List Decl
q28 = `[ public export partial data T : Type where { A : T } ]

q29 : List Decl
q29 = `[ %hint 0 f : a ]

main : IO ()
main = do
  putStrLn (sds q0)
  putStrLn (sds q1)
  putStrLn (sds q2)
  putStrLn (sds q3)
  putStrLn (sds q4)
  putStrLn (sds q5)
  putStrLn (sds q6)
  putStrLn (sds q7)
  putStrLn (sds q8)
  putStrLn (sds q9)
  putStrLn (sds q10)
  putStrLn (sds q11)
  putStrLn (sds q12)
  putStrLn (sds q13)
  putStrLn (sds q14)
  putStrLn (sds q15)
  putStrLn (sds q16)
  putStrLn (sds q17)
  putStrLn (sds q18)
  putStrLn (sds q19)
  putStrLn (sds q20)
  putStrLn (sds q21)
  putStrLn (sds q22)
  putStrLn (sds q23)
  putStrLn (sds q24)
  putStrLn (sds q25)
  putStrLn (sds q26)
  putStrLn (sds q27)
  putStrLn (sds q28)
  putStrLn (sds q29)
