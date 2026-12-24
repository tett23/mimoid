{-# LANGUAGE CPP #-}
-- Foreign.C.Types (ADR 0184). Each type has the instances of the type inside it. The widths
-- are those of the 64-bit targets of macOS and Linux.
module Foreign.C.Types
  ( CChar (..)
  , CSChar (..)
  , CUChar (..)
  , CShort (..)
  , CUShort (..)
  , CInt (..)
  , CUInt (..)
  , CLong (..)
  , CULong (..)
  , CLLong (..)
  , CULLong (..)
  , CSize (..)
  , CPtrdiff (..)
  , CWchar (..)
  , CBool (..)
  , CIntPtr (..)
  , CUIntPtr (..)
  , CFloat (..)
  , CDouble (..)
  ) where

import Data.Bits
import Data.Int (Int16, Int32, Int64, Int8)
import Data.Word (Word16, Word32, Word64, Word8)
import Foreign.Ptr (castPtr)
import Foreign.Storable (Storable (..))

#define C_NUMBER(T,B) \
newtype T = T B ; \
instance Eq T where { T a == T b = a == b ; T a /= T b = a /= b } ; \
instance Ord T where { compare (T a) (T b) = compare a b ; T a < T b = a < b ; T a <= T b = a <= b ; T a > T b = a > b ; T a >= T b = a >= b } ; \
instance Show T where { showsPrec d (T a) = showsPrec d a } ; \
instance Read T where { readsPrec d s = [(T a, rest) | (a, rest) <- readsPrec d s] } ; \
instance Num T where { T a + T b = T (a + b) ; T a - T b = T (a - b) ; T a * T b = T (a * b) ; negate (T a) = T (negate a) ; abs (T a) = T (abs a) ; signum (T a) = T (signum a) ; fromInteger n = T (fromInteger n) } ; \
instance Real T where { toRational (T a) = toRational a ; prim'toReal (T a) = prim'toReal a } ; \
instance Storable T where { sizeOf x = sizeOf (case x of { T a -> a }) ; alignment x = alignment (case x of { T a -> a }) ; peek p = fmap T (peek (castPtr p)) ; poke p (T a) = poke (castPtr p) a }

#define C_INTEGRAL(T,B) \
instance Bounded T where { minBound = T minBound ; maxBound = T maxBound } ; \
instance Enum T where { succ (T a) = T (succ a) ; pred (T a) = T (pred a) ; toEnum n = T (toEnum n) ; fromEnum (T a) = fromEnum a ; enumFrom (T a) = map T (enumFrom a) ; enumFromThen (T a) (T b) = map T (enumFromThen a b) ; enumFromTo (T a) (T b) = map T (enumFromTo a b) ; enumFromThenTo (T a) (T b) (T c) = map T (enumFromThenTo a b c) } ; \
instance Integral T where { quot (T a) (T b) = T (quot a b) ; rem (T a) (T b) = T (rem a b) ; div (T a) (T b) = T (div a b) ; mod (T a) (T b) = T (mod a b) ; quotRem (T a) (T b) = (case quotRem a b of { (q, r) -> (T q, T r) }) ; divMod (T a) (T b) = (case divMod a b of { (q, r) -> (T q, T r) }) ; toInteger (T a) = toInteger a } ; \
instance Bits T where { T a .&. T b = T (a .&. b) ; T a .|. T b = T (a .|. b) ; xor (T a) (T b) = T (xor a b) ; complement (T a) = T (complement a) ; shift (T a) n = T (shift a n) ; shiftL (T a) n = T (shiftL a n) ; shiftR (T a) n = T (shiftR a n) ; unsafeShiftL (T a) n = T (unsafeShiftL a n) ; unsafeShiftR (T a) n = T (unsafeShiftR a n) ; rotate (T a) n = T (rotate a n) ; rotateL (T a) n = T (rotateL a n) ; rotateR (T a) n = T (rotateR a n) ; zeroBits = T zeroBits ; bit n = T (bit n) ; setBit (T a) n = T (setBit a n) ; clearBit (T a) n = T (clearBit a n) ; complementBit (T a) n = T (complementBit a n) ; testBit (T a) n = testBit a n ; popCount (T a) = popCount a ; bitSizeMaybe (T a) = bitSizeMaybe a ; bitSize (T a) = bitSize a ; isSigned (T a) = isSigned a } ; \
instance FiniteBits T where { finiteBitSize (T a) = finiteBitSize a ; countLeadingZeros (T a) = countLeadingZeros a ; countTrailingZeros (T a) = countTrailingZeros a }

#define C_FLOATING(T,B) \
instance Fractional T where { T a / T b = T (a / b) ; fromRational r = T (fromRational r) ; prim'fromReal r = T (prim'fromReal r) ; prim'fromWritten s m n e k = T (prim'fromWritten s m n e k) } ; \
instance RealFrac T where { properFraction (T a) = (case properFraction a of { (n, r) -> (n, T r) }) ; truncate (T a) = truncate a ; round (T a) = round a ; ceiling (T a) = ceiling a ; floor (T a) = floor a } ; \
instance Floating T where { pi = T pi ; exp (T a) = T (exp a) ; log (T a) = T (log a) ; sqrt (T a) = T (sqrt a) ; T a ** T b = T (a ** b) ; logBase (T a) (T b) = T (logBase a b) ; sin (T a) = T (sin a) ; cos (T a) = T (cos a) ; tan (T a) = T (tan a) ; asin (T a) = T (asin a) ; acos (T a) = T (acos a) ; atan (T a) = T (atan a) ; sinh (T a) = T (sinh a) ; cosh (T a) = T (cosh a) ; tanh (T a) = T (tanh a) ; asinh (T a) = T (asinh a) ; acosh (T a) = T (acosh a) ; atanh (T a) = T (atanh a) } ; \
instance RealFloat T where { isNaN (T a) = isNaN a ; isInfinite (T a) = isInfinite a ; isNegativeZero (T a) = isNegativeZero a }

C_NUMBER(CChar, Int8)
C_INTEGRAL(CChar, Int8)

C_NUMBER(CSChar, Int8)
C_INTEGRAL(CSChar, Int8)

C_NUMBER(CUChar, Word8)
C_INTEGRAL(CUChar, Word8)

C_NUMBER(CShort, Int16)
C_INTEGRAL(CShort, Int16)

C_NUMBER(CUShort, Word16)
C_INTEGRAL(CUShort, Word16)

C_NUMBER(CInt, Int32)
C_INTEGRAL(CInt, Int32)

C_NUMBER(CUInt, Word32)
C_INTEGRAL(CUInt, Word32)

C_NUMBER(CLong, Int64)
C_INTEGRAL(CLong, Int64)

C_NUMBER(CULong, Word64)
C_INTEGRAL(CULong, Word64)

C_NUMBER(CLLong, Int64)
C_INTEGRAL(CLLong, Int64)

C_NUMBER(CULLong, Word64)
C_INTEGRAL(CULLong, Word64)

C_NUMBER(CSize, Word64)
C_INTEGRAL(CSize, Word64)

C_NUMBER(CPtrdiff, Int64)
C_INTEGRAL(CPtrdiff, Int64)

C_NUMBER(CWchar, Int32)
C_INTEGRAL(CWchar, Int32)

C_NUMBER(CBool, Word8)
C_INTEGRAL(CBool, Word8)

C_NUMBER(CIntPtr, Int64)
C_INTEGRAL(CIntPtr, Int64)

C_NUMBER(CUIntPtr, Word64)
C_INTEGRAL(CUIntPtr, Word64)

C_NUMBER(CFloat, Float)
C_FLOATING(CFloat, Float)

C_NUMBER(CDouble, Double)
C_FLOATING(CDouble, Double)
