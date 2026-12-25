module Main

import Language.Reflection.TT
import Language.Reflection.TTImp
import Printer

q0 : Name
q0 = `{foo}

q1 : Name
q1 = `{Data.Vect.foo}

q2 : Name
q2 = `{Prelude.(::)}

q3 : Name
q3 = `{(+)}

q4 : TTImp
q4 = `(f x)

q5 : TTImp
q5 = `(f x y)

q6 : TTImp
q6 = `(1)

q7 : TTImp
q7 = `("abc")

q8 : TTImp
q8 = `('c')

q9 : TTImp
q9 = `(1.5)

q10 : TTImp
q10 = `(a + b * c)

q11 : TTImp
q11 = `(-3)

q12 : TTImp
q12 = `(- x)

q13 : TTImp
q13 = `(f $ g x)

q14 : TTImp
q14 = `(x `div` y)

q15 : TTImp
q15 = `(\x => x)

q16 : TTImp
q16 = `(\x, y => f y x)

q17 : TTImp
q17 = `(\x : Int => x)

q18 : TTImp
q18 = `(\1 x : Int => x)

q19 : TTImp
q19 = `(Int -> String)

q20 : TTImp
q20 = `((x : Nat) -> Vect x a)

q21 : TTImp
q21 = `({x : Nat} -> Vect x a)

q22 : TTImp
q22 = `({0 x, y : Nat} -> Vect x a)

q23 : TTImp
q23 = `({auto x : Nat} -> a)

q24 : TTImp
q24 = `({default 3 x : Nat} -> a)

q25 : TTImp
q25 = `(forall x, y . f x)

q26 : TTImp
q26 = `(Show a => a -> String)

q27 : TTImp
q27 = `(_)

q28 : TTImp
q28 = `(?)

q29 : TTImp
q29 = `(?hole)

q30 : TTImp
q30 = `(%search)

q31 : TTImp
q31 = `(Type)

q32 : TTImp
q32 = `([1, x])

q33 : TTImp
q33 = `([])

q34 : TTImp
q34 = `([<x, y])

q35 : TTImp
q35 = `((x, y, z))

q36 : TTImp
q36 = `(())

q37 : TTImp
q37 = `(x = y)

q38 : TTImp
q38 = `((x : Nat ** p x))

q39 : TTImp
q39 = `((x ** p))

q40 : TTImp
q40 = `((f x ** p))

q41 : TTImp
q41 = `((+ x))

q42 : TTImp
q42 = `((x +))

q43 : TTImp
q43 = `((<*>))

q44 : TTImp
q44 = `(f {n = x} y)

q45 : TTImp
q45 = `(f {n} y)

q46 : TTImp
q46 = `(f @{x} y)

q47 : TTImp
q47 = `(if b then x else y)

q48 : TTImp
q48 = `([1 .. x])

q49 : TTImp
q49 = `(let x = 1 in x)

q50 : TTImp
q50 = `(let x : Nat = 1 in x)

q51 : TTImp
q51 = `(case x of { Just y => y; Nothing => 0 })

q52 : TTImp
q52 = `(Prelude.Nil)

q53 : TTImp
q53 = `(MkFunctor {f = ~(IType EmptyFC)} ~(IVar EmptyFC `{foo}))

q54 : TTImp
q54 = `(x.field)

q55 : TTImp
q55 = `(x.field.other)

q56 : TTImp
q56 = `(Lazy a)

q57 : TTImp
q57 = `(Delay x)

q58 : TTImp
q58 = `(Force x)

q59 : TTImp
q59 = `(rewrite p in x)

q60 : TTImp
q60 = `((_ : a) -> b)

q61 : TTImp
q61 = `((x, y : a) -> b)

q62 : TTImp
q62 = `((1 x : a) -> b)

q63 : TTImp
q63 = `({x, y : a} -> b)

q64 : TTImp
q64 = `(\_ => x)

q65 : TTImp
q65 = `(\(x, y) => x)

q66 : TTImp
q66 = `(\case { Just y => y; _ => 0 })

q67 : TTImp
q67 = `(\x, _ : Int => x)

q68 : TTImp
q68 = `(do { x <- f; g x; pure x })

q69 : TTImp
q69 = `(do { let { y = 1 }; pure y })

q70 : TTImp
q70 = `(do { let { f : Int; f = 1 }; pure f })

q71 : TTImp
q71 = `(do { _ <- f; pure x })

q72 : TTImp
q72 = `(let { x = 1; y = 2 } in x)

q73 : TTImp
q73 = `(let { f : Int -> Int; f x = x } in f 1)

q74 : TTImp
q74 = `(let (x, y) = p in x)

q75 : TTImp
q75 = `(let Just x = p | Nothing => 0 in x)

q76 : TTImp
q76 = `(let 1 x = p in x)

q77 : TTImp
q77 = `(case x of { [] => 0; (y :: ys) => 1; n@(S k) => 2; .(f x) => 3; (S _) impossible })

q78 : TTImp
q78 = `(case f x of { Just (y, z) => y z; g => g })

q79 : TTImp
q79 = `([| f x y |])

q80 : TTImp
q80 = `([x + 1 | x <- xs, p x])

q81 : TTImp
q81 = `([1, 3 .. 9])

q82 : TTImp
q82 = `([1 ..])

q83 : TTImp
q83 = `([1, 3 ..])

q84 : TTImp
q84 = `((x, y))

q85 : TTImp
q85 = `((x : a ** y : b ** p x y))

q86 : TTImp
q86 = `((x ** y ** p))

q87 : TTImp
q87 = `((+ 1))

q88 : TTImp
q88 = `((x `f`))

q89 : TTImp
q89 = `((`f` x))

q90 : TTImp
q90 = `((.field))

q91 : TTImp
q91 = `(f | x)

q92 : TTImp
q92 = `(f (g x) (h 2))

q93 : TTImp
q93 = `(x == y && not z)

q94 : TTImp
q94 = `(x :: y :: zs)

q95 : TTImp
q95 = `(f . g $ x)

q96 : TTImp
q96 = `(f { x := 1, y.z $= g } r)

q97 : TTImp
q97 = `({ x := 1 } r)

q98 : TTImp
q98 = `(\x => \y => x y)

q99 : TTImp
q99 = `(a -> b -> c)

q100 : TTImp
q100 = `((a, b) => c => d)

q101 : TTImp
q101 = `(Int -> Bits8 -> Char -> Double -> Integer -> World)

q102 : TTImp
q102 = `("")

q103 : TTImp
q103 = `("a\nb\"c")

q104 : TTImp
q104 = `(0x1F)

q105 : TTImp
q105 = `(A.B.f x)

q106 : TTImp
q106 = `(((x)))

q107 : TTImp
q107 = `(Inf a)

q108 : TTImp
q108 = `(let f = \x => x in f)

q109 : TTImp
q109 = `(\x : Nat, y => x)

q110 : TTImp
q110 = `(- 3)

q111 : TTImp
q111 = `(a - 3)

q112 : TTImp
q112 = `(-3 + a)

q113 : TTImp
q113 = `(-a * b)

q114 : TTImp
q114 = `(assert_total x)

q115 : TTImp
q115 = `(f {n = _} @{%search})

q116 : TTImp
q116 = `((,) a)

q117 : TTImp
q117 = `(f ())

q118 : TTImp
q118 = `(Nothing)

q119 : TTImp
q119 = `(?x y)

q120 : TTImp
q120 = `((x : a ** y ** p))

q121 : TTImp
q121 = `((x ** y : b ** p))

q122 : TTImp
q122 = `((f x ** y ** p))

q123 : TTImp
q123 = `(#""#)

q124 : TTImp
q124 = `(- - x)

q125 : TTImp
q125 = `(- x * - y + z)

q126 : TTImp
q126 = `(a + b * c - d == e && f)

q127 : TTImp
q127 = `(a $ b $ \x => x + 1)

q128 : TTImp
q128 = `((- x))

q129 : TTImp
q129 = `((a + b *))

q130 : TTImp
q130 = `(\x => case x of { Z => \y => y; S k => \z => k })

q131 : TTImp
q131 = `(let f = g in f . f)

q132 : TTImp
q132 = `((x) `f` (y))

q133 : TTImp
q133 = `(Lazy (Inf a))

q134 : TTImp
q134 = `(\x => (let y = x in y, x))

q135 : TTImp
q135 = `(proof2 (Just "x") 'y' .length)

q136 : TTImp
q136 = `([| (f x) + y |])

q137 : TTImp
q137 = `([| (x, y) |])

q138 : TTImp
q138 = `((- a + b))

q139 : TTImp
q139 = `(h (- (- 3) * b))

q140 : TTImp
q140 = `([case x of { y => y }, \case { Z => a }, \(S n) => n])

q141 : TTImp
q141 = `([if a then b else c, let { f : Int; f = 1 } in f, let (S n) = x in n])

q142 : TTImp
q142 = `([do { let { x = 1 }; y }, do { x <- a; b }, do { let { x : Nat; x = 1 }; x }, do { let { (x, y) = p }; x }])

q143 : TTImp
q143 = `([1, "a", [1 .. 2], [x | x <- y], [| f x |], (+ 1), (.a), \x => x, {a := 1}, "", 'c', 1.5, -3])

q144 : TTImp
q144 = `([f x {y = 1} @{z} | w, x.y.z, x :: y, Lazy a, Force b, rewrite p in q, [< 1], [1, 2], []])

q145 : TTImp
q145 = `(a :: case x of { y => y })

q146 : TTImp
q146 = `(do { rewrite p; rewrite q; f x })

q147 : TTImp
q147 = `(g [_, ?, ?h, Type, Int, ()] ((x : Int) -> y) (x -> y) (x = y) %search)

main : IO ()
main = do
  putStrLn (snm q0)
  putStrLn (snm q1)
  putStrLn (snm q2)
  putStrLn (snm q3)
  putStrLn (st q4)
  putStrLn (st q5)
  putStrLn (st q6)
  putStrLn (st q7)
  putStrLn (st q8)
  putStrLn (st q9)
  putStrLn (st q10)
  putStrLn (st q11)
  putStrLn (st q12)
  putStrLn (st q13)
  putStrLn (st q14)
  putStrLn (st q15)
  putStrLn (st q16)
  putStrLn (st q17)
  putStrLn (st q18)
  putStrLn (st q19)
  putStrLn (st q20)
  putStrLn (st q21)
  putStrLn (st q22)
  putStrLn (st q23)
  putStrLn (st q24)
  putStrLn (st q25)
  putStrLn (st q26)
  putStrLn (st q27)
  putStrLn (st q28)
  putStrLn (st q29)
  putStrLn (st q30)
  putStrLn (st q31)
  putStrLn (st q32)
  putStrLn (st q33)
  putStrLn (st q34)
  putStrLn (st q35)
  putStrLn (st q36)
  putStrLn (st q37)
  putStrLn (st q38)
  putStrLn (st q39)
  putStrLn (st q40)
  putStrLn (st q41)
  putStrLn (st q42)
  putStrLn (st q43)
  putStrLn (st q44)
  putStrLn (st q45)
  putStrLn (st q46)
  putStrLn (st q47)
  putStrLn (st q48)
  putStrLn (st q49)
  putStrLn (st q50)
  putStrLn (st q51)
  putStrLn (st q52)
  putStrLn (st q53)
  putStrLn (st q54)
  putStrLn (st q55)
  putStrLn (st q56)
  putStrLn (st q57)
  putStrLn (st q58)
  putStrLn (st q59)
  putStrLn (st q60)
  putStrLn (st q61)
  putStrLn (st q62)
  putStrLn (st q63)
  putStrLn (st q64)
  putStrLn (st q65)
  putStrLn (st q66)
  putStrLn (st q67)
  putStrLn (st q68)
  putStrLn (st q69)
  putStrLn (st q70)
  putStrLn (st q71)
  putStrLn (st q72)
  putStrLn (st q73)
  putStrLn (st q74)
  putStrLn (st q75)
  putStrLn (st q76)
  putStrLn (st q77)
  putStrLn (st q78)
  putStrLn (st q79)
  putStrLn (st q80)
  putStrLn (st q81)
  putStrLn (st q82)
  putStrLn (st q83)
  putStrLn (st q84)
  putStrLn (st q85)
  putStrLn (st q86)
  putStrLn (st q87)
  putStrLn (st q88)
  putStrLn (st q89)
  putStrLn (st q90)
  putStrLn (st q91)
  putStrLn (st q92)
  putStrLn (st q93)
  putStrLn (st q94)
  putStrLn (st q95)
  putStrLn (st q96)
  putStrLn (st q97)
  putStrLn (st q98)
  putStrLn (st q99)
  putStrLn (st q100)
  putStrLn (st q101)
  putStrLn (st q102)
  putStrLn (st q103)
  putStrLn (st q104)
  putStrLn (st q105)
  putStrLn (st q106)
  putStrLn (st q107)
  putStrLn (st q108)
  putStrLn (st q109)
  putStrLn (st q110)
  putStrLn (st q111)
  putStrLn (st q112)
  putStrLn (st q113)
  putStrLn (st q114)
  putStrLn (st q115)
  putStrLn (st q116)
  putStrLn (st q117)
  putStrLn (st q118)
  putStrLn (st q119)
  putStrLn (st q120)
  putStrLn (st q121)
  putStrLn (st q122)
  putStrLn (st q123)
  putStrLn (st q124)
  putStrLn (st q125)
  putStrLn (st q126)
  putStrLn (st q127)
  putStrLn (st q128)
  putStrLn (st q129)
  putStrLn (st q130)
  putStrLn (st q131)
  putStrLn (st q132)
  putStrLn (st q133)
  putStrLn (st q134)
  putStrLn (st q135)
  putStrLn (st q136)
  putStrLn (st q137)
  putStrLn (st q138)
  putStrLn (st q139)
  putStrLn (st q140)
  putStrLn (st q141)
  putStrLn (st q142)
  putStrLn (st q143)
  putStrLn (st q144)
  putStrLn (st q145)
  putStrLn (st q146)
  putStrLn (st q147)
