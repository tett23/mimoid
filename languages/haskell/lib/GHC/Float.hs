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
