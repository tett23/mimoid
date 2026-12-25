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

import GHC.Word (Word32, Word64)
import Numeric (floatToDigits)

prim'floatToDouble :: Float -> Double
prim'doubleToFloat :: Double -> Float
prim'intToDouble :: Int -> Double
prim'truncDouble :: Double -> Int
prim'doubleToBits :: Double -> Int
prim'bitsToDouble :: Int -> Double
prim'andInt, prim'orInt, prim'shiftLInt, prim'lshrWord :: Int -> Int -> Int
prim'narrowWord32 :: Int -> Word32
prim'word32ToInt :: Word32 -> Int
prim'narrowWord64 :: Int -> Word64
prim'word64ToInt :: Word64 -> Int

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

castWord64ToDouble :: Word64 -> Double
castWord64ToDouble w = prim'bitsToDouble (prim'word64ToInt w)

castDoubleToWord64 :: Double -> Word64
castDoubleToWord64 x = prim'narrowWord64 (prim'doubleToBits x)

-- A Float is a Double that binary32 can represent (ADR 0169), so its bits are made from those
-- of the Double: the exponent has another bias, and a subnormal Float is a normal Double.
castWord32ToFloat :: Word32 -> Float
castWord32ToFloat w =
  let !n = prim'word32ToInt w
      !sign = prim'shiftLInt (prim'lshrWord n 31) 63
      !e = prim'andInt (prim'lshrWord n 23) 255
      !m = prim'andInt n 8388607
      !size
        | e == 0 = prim'doubleToBits (prim'intToDouble m * 1.401298464324817e-45)
        | otherwise = prim'orInt (prim'shiftLInt (if e == 255 then 2047 else e + 896) 52) (prim'shiftLInt m 29)
  in prim'doubleToFloat (prim'bitsToDouble (prim'orInt sign size))

castFloatToWord32 :: Float -> Word32
castFloatToWord32 x =
  let !b = prim'doubleToBits (prim'floatToDouble x)
      !sign = prim'shiftLInt (prim'lshrWord b 63) 31
      !e = prim'andInt (prim'lshrWord b 52) 2047
      !m = prim'lshrWord (prim'andInt b 4503599627370495) 29
      !size
        | e == 2047 = prim'orInt 2139095040 m
        | e > 896 = prim'orInt (prim'shiftLInt (e - 896) 23) m
        | otherwise = prim'truncDouble (abs (prim'floatToDouble x) * 7.1362384635298e44)
  in prim'narrowWord32 (prim'orInt sign size)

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
