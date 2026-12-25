-- The bits of floating-point numbers (ADR 0181). GHC.Exts reads and writes the arrays of Float and
-- Double with them (ADR 0205). It cannot import GHC.Float, which needs Numeric and Data.Char and
-- so the tables of Unicode, which need GHC.Exts.
module GHC.Internal.FloatBits
  ( castWord64ToDouble
  , castDoubleToWord64
  , castWord32ToFloat
  , castFloatToWord32
  ) where

import GHC.Word (Word32, Word64)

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
