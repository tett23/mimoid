{-# LANGUAGE MagicHash #-}
module Main where
import Data.Bits
import Data.Function ((&))
import GHC.Exts
newtype V = V [String]
instance Show V where show (V s) = unwords s
instance Eq V where V a == V b = a == b
instance Num V where
  V a + V b = V (["("]++a++["+"]++b++[")"])
  V a - V b = V (["("]++a++["-"]++b++[")"])
  V a * V b = V (["("]++a++["*"]++b++[")"])
  negate (V a) = V (["neg("]++a++[")"])
  abs = id
  signum = id
  fromInteger n = V [show n]
infixl 6 <+
infixr 6 +>
infix 6 <+>
infixl 7 *.
infixr 5 >+
infixl 5 +<
infixl 6 `plus`
infix 4 ===
(<+), (+>), (<+>), (*.), (>+), (+<), (===), plus, (|+|) :: Int -> Int -> Int
a <+ b = a * 10 + b
a +> b = a * 10 + b
a <+> b = a * 10 + b
a *. b = a * 10 + b
a >+ b = a * 10 + b
a +< b = a * 10 + b
a === b = a * 10 + b
plus a b = a * 10 + b
a |+| b = a * 10 + b
x, y :: Int
x = 7
y = 3
d :: Double
d = 2.5
f1 :: Int -> String
f1 (-1) = "m1"
f1 (- 2) = "m2"
f1 _ = "o"
f2 :: [Int] -> String
f2 (-1 : _) = "neg"
f2 (1 : _) = "pos"
f2 (3 : -4 : _) = "34"
f2 _ = "o"
f3 :: Double -> String
f3 (-0.5) = "h"
f3 _ = "o"
f4 :: Maybe Int -> String
f4 (Just (-3)) = "j"
f4 _ = "o"
infixl 7 :*:
infixl 6 :+:
infixr 6 :%:
data P = Int :*: Int | Int :+: Int | Int :%: Int
p :: P -> String
p (x :*: -1) = "a" ++ show x
p (-2 :*: x) = "b" ++ show x
p (x :+: -1) = "c" ++ show x
p (-1 :%: x) = "d" ++ show x
p _ = "o"
main :: IO ()
main = do
  print (-7 `mod` 3)
  print (-7 `div` 2)
  print (-x `mod` y)
  print (-x `rem` y)
  print (-2 ^ 2)
  print (- x ^ y)
  print (-x * y)
  print ((-7) `mod` 3)
  print ((- 5))
  print ((-x))
  print ((subtract 1) 5)
  print (map (subtract x) [1,2])
  print (map (\v -> v - 1) [1,2])
  print (x == -y)
  print ([-1, -x, 2 - 1])
  print (x == -y + 1)
  print (-x + y)
  print (-x - y)
  print (y - x - y)
  print (-x <+ y)
  print (-x *. y)
  print (-x >+ y)
  print (-x +< y)
  print (y >+ -x)
  print (y +< -x)
  print (y === -x)
  print (-x `plus` y)
  print (-x |+| y)
  print (-x *. y + 1)
  print (-x *. y >+ 2 ^ 2)
  print (-(x + y) * 2)
  print (- id 3 + 1)
  print (-3 * V ["a"] + 2)
  print (-V ["a"] * V ["b"])
  print (- V ["a"] * V ["b"] - V ["c"] * V ["d"])
  print (-d * 2)
  print (-d / 2 + 1)
  print (-1 `shiftL` 2 :: Int)
  print ((-1) `shiftL` 2 :: Int)
  print (-x .&. y)
  print (-x `xor` y)
  print (f1 (-1) ++ f1 (-2) ++ f1 1)
  print (f2 [-1] ++ f2 [1] ++ f2 [3,-4])
  print (f3 (-0.5) ++ f3 0.5)
  print (f4 (Just (-3)))
  print ((- 2 +) 3)
  print ((- 2 >+) 3)
  print ((== -2) 3)
  print ((>+ -2) 3)
  print ((>+ - 2 * 3) 1)
  print ((+ (-2)) 3)
  print (if x > 0 then -x else -y)
  print (let g = \v -> -v * v in g 3)
  print (negate x `mod` y)
  print (-x `mod` y == -1)
  print (-x `mod` y `mod` 2)
  print (- x `div` y * y)
  print ((\(-1) -> 'a') (-1 :: Int))
  print (case -1 :: Int of { -1 -> 'n'; _ -> 'o' })
  print (max (-x) y)
  print (show (-x))
  print ((-x, -y))
  print (-x : [-y])
  print ([-x .. -y])
  print ([-3, -1 .. 3 :: Int])
  print (-0.0 :: Double)
  print (x Prelude.- 1)
  print ((Prelude.- 1) 5)
  print (-x Prelude.* y)
  print (- 7 `mod` 3 :: Int)
  print (abs $ -x)
  print ((-) 5 3)
  print (subtract 5 $ -3 * 2)
  print ((- 2 +>) 3)
  print ((- 2 <+>) 3)
  print ((- 2 * 3 +) 1)
  print ((- 2 + 3 +) 1)
  print ((- 2 + 3 +>) 1)
  print ((>+ -2 + 3) 1)
  print ((>+ -2 >+ 3) 1)
  print ((== -2 + 3) 1)
  print (I# (5# +# -1#))
  print (I# (-1# +# 5#))
  print (I# (-2# *# 3#))
  print (I# (5# -# -1#))
  print (I# (5# +# -0x2#))
  print (I# (-1#))
  print (-2 & (+ 1))
  print ((- x) & (+ 1))
  print (negate $ -x * y)
  print (p (7 :*: (-1)) ++ p ((-2) :*: 7) ++ p (7 :+: (-1)) ++ p ((-1) :%: 7))
  print (p (7 :*: 1) ++ p (2 :*: 7) ++ p (7 :+: 1) ++ p (1 :%: 7))
