-- The types and the conversions of floating-point numbers (ADR 0181).
module GHC.Float
  ( Float
  , Double
  , Floating (..)
  , RealFloat (..)
  , float2Double
  , double2Float
  , int2Double
  , double2Int
  , int2Float
  , float2Int
  , castWord64ToDouble
  , castDoubleToWord64
  , castWord32ToFloat
  , castFloatToWord32
  , showSignedFloat
  , floatToDigits
  , roundTo
  ) where

import GHC.Internal.FloatBits (castDoubleToWord64, castFloatToWord32, castWord32ToFloat, castWord64ToDouble)
import Numeric (floatToDigits)

prim'floatToDouble :: Float -> Double
prim'doubleToFloat :: Double -> Float
prim'intToDouble :: Int -> Double
prim'truncDouble :: Double -> Int

float2Double :: Float -> Double
float2Double x = prim'floatToDouble x

double2Float :: Double -> Float
double2Float x = prim'doubleToFloat x

int2Double :: Int -> Double
int2Double n = prim'intToDouble n

double2Int :: Double -> Int
double2Int x = prim'truncDouble x

int2Float :: Int -> Float
int2Float n = toEnum n

float2Int :: Float -> Int
float2Int x = prim'truncDouble (prim'floatToDouble x)

showSignedFloat :: RealFloat a => (a -> ShowS) -> Int -> a -> ShowS
showSignedFloat showPos p x
  | x < 0 || isNegativeZero x = showParen (p > 6) (showChar '-' . showPos (negate x))
  | otherwise = showPos x

-- `d` digits of a number in base `base`, whose half goes to the even digit, and 1 before them
-- if they overflow (as in ghc-internal 9.1003.0).
roundTo :: Int -> Int -> [Int] -> (Int, [Int])
roundTo base d is = case go d True is of
  (0, ds) -> (0, ds)
  (_, ds) -> (1, 1 : ds)
  where
    half = base `quot` 2
    go n _ [] = (0, replicate n 0)
    go 0 e (x : xs)
      | x == half && e && all (== 0) xs = (0, [])
      | otherwise = (if x >= half then 1 else 0, [])
    go n _ (i : xs) =
      let (c, ds) = go (n - 1) (even i) xs
          i' = c + i
      in if i' == base then (1, 0 : ds) else (0, i' : ds)
