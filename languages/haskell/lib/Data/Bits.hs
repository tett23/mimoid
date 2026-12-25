-- Bit operations (ADR 0049, ADR 0069, ADR 0173, ADR 0175).
module Data.Bits
  ( Bits (..)
  , FiniteBits (..)
  ) where

import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))
import Data.Ord (Down (..))
import GHC.Int (Int16, Int32, Int64, Int8)
import GHC.Word (Word16, Word32, Word64, Word8)

infixl 8 `shift`, `rotate`, `shiftL`, `shiftR`, `rotateL`, `rotateR`
infixl 7 .&.
infixl 6 `xor`
infixl 5 .|.

class Eq a => Bits a where
  (.&.), (.|.), xor :: a -> a -> a
  complement :: a -> a
  shift, shiftL, shiftR, unsafeShiftL, unsafeShiftR :: a -> Int -> a
  rotate, rotateL, rotateR :: a -> Int -> a
  zeroBits :: a
  bit :: Int -> a
  setBit, clearBit, complementBit :: a -> Int -> a
  testBit :: a -> Int -> Bool
  popCount :: a -> Int
  bitSizeMaybe :: a -> Maybe Int
  bitSize :: a -> Int
  isSigned :: a -> Bool

  shift x n
    | n > 0 = shiftL x n
    | n < 0 = shiftR x (negate n)
    | otherwise = x
  shiftL x n = shift x n
  shiftR x n = shift x (negate n)
  unsafeShiftL x n = shiftL x n
  unsafeShiftR x n = shiftR x n
  rotate x n
    | n > 0 = rotateL x n
    | n < 0 = rotateR x (negate n)
    | otherwise = x
  rotateL x n = rotate x n
  rotateR x n = rotate x (negate n)
  zeroBits = clearBit (bit 0) 0
  setBit x i = x .|. bit i
  clearBit x i = x .&. complement (bit i)
  complementBit x i = x `xor` bit i
  bitSize x = case bitSizeMaybe x of
    Just n -> n
    Nothing -> error "bitSize is undefined"

class Bits a => FiniteBits a where
  finiteBitSize :: a -> Int
  countLeadingZeros, countTrailingZeros :: a -> Int

prim'integerIsSmall :: Integer -> Bool
prim'integerSmallVal :: Integer -> Int
prim'intToInteger :: Int -> Integer
prim'shiftLInteger, prim'shiftRInteger :: Integer -> Int -> Integer

-- The operations of `Int`, on 64 bits.
prim'andInt, prim'orInt, prim'xorInt, prim'shiftLInt, prim'shiftRInt, prim'lshrWord :: Int -> Int -> Int

-- The operations of each type wrap their results to the width. The amount of a shift is at
-- least 0 and less than the width.
prim'andWord, prim'orWord, prim'xorWord :: Word -> Word -> Word
prim'notWord :: Word -> Word
prim'shiftLWord, prim'shiftRWord :: Word -> Int -> Word
prim'narrowWord :: Int -> Word
prim'wordToInt :: Word -> Int
prim'andWord8, prim'orWord8, prim'xorWord8 :: Word8 -> Word8 -> Word8
prim'notWord8 :: Word8 -> Word8
prim'shiftLWord8, prim'shiftRWord8 :: Word8 -> Int -> Word8
prim'narrowWord8 :: Int -> Word8
prim'word8ToInt :: Word8 -> Int
prim'andWord16, prim'orWord16, prim'xorWord16 :: Word16 -> Word16 -> Word16
prim'notWord16 :: Word16 -> Word16
prim'shiftLWord16, prim'shiftRWord16 :: Word16 -> Int -> Word16
prim'narrowWord16 :: Int -> Word16
prim'word16ToInt :: Word16 -> Int
prim'andWord32, prim'orWord32, prim'xorWord32 :: Word32 -> Word32 -> Word32
prim'notWord32 :: Word32 -> Word32
prim'shiftLWord32, prim'shiftRWord32 :: Word32 -> Int -> Word32
prim'narrowWord32 :: Int -> Word32
prim'word32ToInt :: Word32 -> Int
prim'andWord64, prim'orWord64, prim'xorWord64 :: Word64 -> Word64 -> Word64
prim'notWord64 :: Word64 -> Word64
prim'shiftLWord64, prim'shiftRWord64 :: Word64 -> Int -> Word64
prim'narrowWord64 :: Int -> Word64
prim'word64ToInt :: Word64 -> Int
prim'andInt8, prim'orInt8, prim'xorInt8 :: Int8 -> Int8 -> Int8
prim'notInt8 :: Int8 -> Int8
prim'shiftLInt8, prim'shiftRInt8 :: Int8 -> Int -> Int8
prim'narrowInt8 :: Int -> Int8
prim'int8ToInt :: Int8 -> Int
prim'andInt16, prim'orInt16, prim'xorInt16 :: Int16 -> Int16 -> Int16
prim'notInt16 :: Int16 -> Int16
prim'shiftLInt16, prim'shiftRInt16 :: Int16 -> Int -> Int16
prim'narrowInt16 :: Int -> Int16
prim'int16ToInt :: Int16 -> Int
prim'andInt32, prim'orInt32, prim'xorInt32 :: Int32 -> Int32 -> Int32
prim'notInt32 :: Int32 -> Int32
prim'shiftLInt32, prim'shiftRInt32 :: Int32 -> Int -> Int32
prim'narrowInt32 :: Int -> Int32
prim'int32ToInt :: Int32 -> Int
prim'andInt64, prim'orInt64, prim'xorInt64 :: Int64 -> Int64 -> Int64
prim'notInt64 :: Int64 -> Int64
prim'shiftLInt64, prim'shiftRInt64 :: Int64 -> Int -> Int64
prim'narrowInt64 :: Int -> Int64
prim'int64ToInt :: Int64 -> Int

-- The number of ones in the 64 bits.
popCount64 :: Int -> Int
popCount64 x0 =
  let !x1 = x0 - prim'andInt (prim'lshrWord x0 1) 0x5555555555555555
      !x2 = prim'andInt x1 0x3333333333333333 + prim'andInt (prim'lshrWord x1 2) 0x3333333333333333
      !x3 = prim'andInt (x2 + prim'lshrWord x2 4) 0x0f0f0f0f0f0f0f0f
  in prim'lshrWord (x3 * 0x0101010101010101) 56

-- The number of zeros above the highest one of the 64 bits.
leadingZeros64 :: Int -> Int
leadingZeros64 x0 =
  let !x1 = prim'orInt x0 (prim'lshrWord x0 1)
      !x2 = prim'orInt x1 (prim'lshrWord x1 2)
      !x3 = prim'orInt x2 (prim'lshrWord x2 4)
      !x4 = prim'orInt x3 (prim'lshrWord x3 8)
      !x5 = prim'orInt x4 (prim'lshrWord x4 16)
      !x6 = prim'orInt x5 (prim'lshrWord x5 32)
  in 64 - popCount64 x6

-- The number of zeros below the lowest one of the bits, which are not all zero.
trailingZeros64 :: Int -> Int
trailingZeros64 x = popCount64 (prim'andInt x (negate x) - 1)

-- One bit (ADR 0214).
instance Bits Bool where
  (.&.) = (&&)
  (.|.) = (||)
  xor = (/=)
  complement = not
  shift x 0 = x
  shift _ _ = False
  rotate x _ = x
  bit 0 = True
  bit _ = False
  testBit x 0 = x
  testBit _ _ = False
  bitSizeMaybe _ = Just 1
  bitSize _ = 1
  isSigned _ = False
  popCount False = 0
  popCount True = 1

instance FiniteBits Bool where
  finiteBitSize _ = 1
  countTrailingZeros x = if x then 0 else 1
  countLeadingZeros x = if x then 0 else 1

instance Bits Int where
  (.&.) = prim'andInt
  (.|.) = prim'orInt
  xor = prim'xorInt
  complement x = prim'xorInt x (-1)
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 64 = 0
    | otherwise = prim'shiftLInt x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 64 = if x < 0 then -1 else 0
    | otherwise = prim'shiftRInt x n
  unsafeShiftL = prim'shiftLInt
  unsafeShiftR = prim'shiftRInt
  rotateL !x !n =
    prim'orInt
      (prim'shiftLInt x (prim'andInt n 63))
      (prim'lshrWord (prim'lshrWord x 1) (63 - prim'andInt n 63))
  rotateR !x !n =
    prim'orInt
      (prim'lshrWord x (prim'andInt n 63))
      (prim'shiftLInt (prim'shiftLInt x 1) (63 - prim'andInt n 63))
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 64 = False
    | otherwise = prim'andInt (prim'shiftRInt x i) 1 /= 0
  popCount x = popCount64 x
  bitSizeMaybe _ = Just 64
  bitSize _ = 64
  isSigned _ = True

instance FiniteBits Int where
  finiteBitSize _ = 64
  countLeadingZeros x = leadingZeros64 x
  countTrailingZeros x = if x == 0 then 64 else trailingZeros64 x

-- A negative Integer stands for a two's complement with ones above it without end.
instance Bits Integer where
  a .&. b = bigBitwise prim'andInt a b
  a .|. b = bigBitwise prim'orInt a b
  xor a b = bigBitwise prim'xorInt a b
  complement x = negate x - 1
  shift x n = if n >= 0 then shiftL x n else shiftR x (negate n)
  shiftL x n
    | n < 0 = prim'overflowError
    | otherwise = prim'shiftLInteger x n
  shiftR x n
    | n < 0 = prim'overflowError
    | otherwise = prim'shiftRInteger x n
  rotate = shift
  rotateL = shiftL
  rotateR = shiftR
  zeroBits = 0
  bit n = shiftL 1 n
  -- A position below 0 shows the sign, as in GHC.
  testBit x n = if n < 0 then x < 0 else odd (shiftR x n)
  popCount x = if x < 0 then negate (onesOf (negate x)) else onesOf x
  bitSizeMaybe _ = Nothing
  bitSize _ = error "Data.Bits.bitSize(Integer)"
  isSigned _ = True

-- The operation on each bit, 60 bits at a time from the lowest until both numbers are
-- immediates. The operation of two immediates is an immediate.
bigBitwise :: (Int -> Int -> Int) -> Integer -> Integer -> Integer
bigBitwise op !a !b
  | prim'integerIsSmall a && prim'integerIsSmall b =
      prim'intToInteger (op (prim'integerSmallVal a) (prim'integerSmallVal b))
  | otherwise = case (divMod a 1152921504606846976, divMod b 1152921504606846976) of
      ((qa, ra), (qb, rb)) ->
        bigBitwise op qa qb * 1152921504606846976
          + prim'intToInteger (op (prim'integerSmallVal ra) (prim'integerSmallVal rb))

-- The number of ones in n >= 0.
onesOf :: Integer -> Int
onesOf !n
  | prim'integerIsSmall n = popCount64 (prim'integerSmallVal n)
  | otherwise = case divMod n 1152921504606846976 of
      (q, r) -> popCount64 (prim'integerSmallVal r) + onesOf q

instance Bits Word where
  (.&.) = prim'andWord
  (.|.) = prim'orWord
  xor = prim'xorWord
  complement = prim'notWord
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 64 = 0
    | otherwise = prim'shiftLWord x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 64 = 0
    | otherwise = prim'shiftRWord x n
  unsafeShiftL = prim'shiftLWord
  unsafeShiftR = prim'shiftRWord
  rotateL !x !n =
    prim'narrowWord
      ( prim'orInt
          (prim'shiftLInt (prim'wordToInt x) (prim'andInt n 63))
          (prim'lshrWord (prim'lshrWord (prim'wordToInt x) 1) (63 - prim'andInt n 63))
      )
  rotateR !x !n =
    prim'narrowWord
      ( prim'orInt
          (prim'lshrWord (prim'wordToInt x) (prim'andInt n 63))
          (prim'shiftLInt (prim'shiftLInt (prim'wordToInt x) 1) (63 - prim'andInt n 63))
      )
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 64 = False
    | otherwise = prim'andInt (prim'shiftRInt (prim'wordToInt x) i) 1 /= 0
  popCount x = popCount64 (prim'wordToInt x)
  bitSizeMaybe _ = Just 64
  bitSize _ = 64
  isSigned _ = False

instance FiniteBits Word where
  finiteBitSize _ = 64
  countLeadingZeros x = leadingZeros64 (prim'wordToInt x)
  countTrailingZeros x = if x == 0 then 64 else trailingZeros64 (prim'wordToInt x)

instance Bits Word8 where
  (.&.) = prim'andWord8
  (.|.) = prim'orWord8
  xor = prim'xorWord8
  complement = prim'notWord8
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 8 = 0
    | otherwise = prim'shiftLWord8 x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 8 = 0
    | otherwise = prim'shiftRWord8 x n
  unsafeShiftL = prim'shiftLWord8
  unsafeShiftR = prim'shiftRWord8
  rotateL !x !n =
    prim'narrowWord8
      ( prim'orInt
          (prim'shiftLInt (prim'word8ToInt x) (prim'andInt n 7))
          (prim'lshrWord (prim'word8ToInt x) (8 - prim'andInt n 7))
      )
  rotateR !x !n =
    prim'narrowWord8
      ( prim'orInt
          (prim'lshrWord (prim'word8ToInt x) (prim'andInt n 7))
          (prim'shiftLInt (prim'word8ToInt x) (8 - prim'andInt n 7))
      )
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 8 = False
    | otherwise = prim'andInt (prim'shiftRInt (prim'word8ToInt x) i) 1 /= 0
  popCount x = popCount64 (prim'word8ToInt x)
  bitSizeMaybe _ = Just 8
  bitSize _ = 8
  isSigned _ = False

instance FiniteBits Word8 where
  finiteBitSize _ = 8
  countLeadingZeros x = leadingZeros64 (prim'word8ToInt x) - 56
  countTrailingZeros x = if x == 0 then 8 else trailingZeros64 (prim'word8ToInt x)

instance Bits Word16 where
  (.&.) = prim'andWord16
  (.|.) = prim'orWord16
  xor = prim'xorWord16
  complement = prim'notWord16
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 16 = 0
    | otherwise = prim'shiftLWord16 x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 16 = 0
    | otherwise = prim'shiftRWord16 x n
  unsafeShiftL = prim'shiftLWord16
  unsafeShiftR = prim'shiftRWord16
  rotateL !x !n =
    prim'narrowWord16
      ( prim'orInt
          (prim'shiftLInt (prim'word16ToInt x) (prim'andInt n 15))
          (prim'lshrWord (prim'word16ToInt x) (16 - prim'andInt n 15))
      )
  rotateR !x !n =
    prim'narrowWord16
      ( prim'orInt
          (prim'lshrWord (prim'word16ToInt x) (prim'andInt n 15))
          (prim'shiftLInt (prim'word16ToInt x) (16 - prim'andInt n 15))
      )
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 16 = False
    | otherwise = prim'andInt (prim'shiftRInt (prim'word16ToInt x) i) 1 /= 0
  popCount x = popCount64 (prim'word16ToInt x)
  bitSizeMaybe _ = Just 16
  bitSize _ = 16
  isSigned _ = False

instance FiniteBits Word16 where
  finiteBitSize _ = 16
  countLeadingZeros x = leadingZeros64 (prim'word16ToInt x) - 48
  countTrailingZeros x = if x == 0 then 16 else trailingZeros64 (prim'word16ToInt x)

instance Bits Word32 where
  (.&.) = prim'andWord32
  (.|.) = prim'orWord32
  xor = prim'xorWord32
  complement = prim'notWord32
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 32 = 0
    | otherwise = prim'shiftLWord32 x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 32 = 0
    | otherwise = prim'shiftRWord32 x n
  unsafeShiftL = prim'shiftLWord32
  unsafeShiftR = prim'shiftRWord32
  rotateL !x !n =
    prim'narrowWord32
      ( prim'orInt
          (prim'shiftLInt (prim'word32ToInt x) (prim'andInt n 31))
          (prim'lshrWord (prim'word32ToInt x) (32 - prim'andInt n 31))
      )
  rotateR !x !n =
    prim'narrowWord32
      ( prim'orInt
          (prim'lshrWord (prim'word32ToInt x) (prim'andInt n 31))
          (prim'shiftLInt (prim'word32ToInt x) (32 - prim'andInt n 31))
      )
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 32 = False
    | otherwise = prim'andInt (prim'shiftRInt (prim'word32ToInt x) i) 1 /= 0
  popCount x = popCount64 (prim'word32ToInt x)
  bitSizeMaybe _ = Just 32
  bitSize _ = 32
  isSigned _ = False

instance FiniteBits Word32 where
  finiteBitSize _ = 32
  countLeadingZeros x = leadingZeros64 (prim'word32ToInt x) - 32
  countTrailingZeros x = if x == 0 then 32 else trailingZeros64 (prim'word32ToInt x)

instance Bits Word64 where
  (.&.) = prim'andWord64
  (.|.) = prim'orWord64
  xor = prim'xorWord64
  complement = prim'notWord64
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 64 = 0
    | otherwise = prim'shiftLWord64 x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 64 = 0
    | otherwise = prim'shiftRWord64 x n
  unsafeShiftL = prim'shiftLWord64
  unsafeShiftR = prim'shiftRWord64
  rotateL !x !n =
    prim'narrowWord64
      ( prim'orInt
          (prim'shiftLInt (prim'word64ToInt x) (prim'andInt n 63))
          (prim'lshrWord (prim'lshrWord (prim'word64ToInt x) 1) (63 - prim'andInt n 63))
      )
  rotateR !x !n =
    prim'narrowWord64
      ( prim'orInt
          (prim'lshrWord (prim'word64ToInt x) (prim'andInt n 63))
          (prim'shiftLInt (prim'shiftLInt (prim'word64ToInt x) 1) (63 - prim'andInt n 63))
      )
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 64 = False
    | otherwise = prim'andInt (prim'shiftRInt (prim'word64ToInt x) i) 1 /= 0
  popCount x = popCount64 (prim'word64ToInt x)
  bitSizeMaybe _ = Just 64
  bitSize _ = 64
  isSigned _ = False

instance FiniteBits Word64 where
  finiteBitSize _ = 64
  countLeadingZeros x = leadingZeros64 (prim'word64ToInt x)
  countTrailingZeros x = if x == 0 then 64 else trailingZeros64 (prim'word64ToInt x)

instance Bits Int8 where
  (.&.) = prim'andInt8
  (.|.) = prim'orInt8
  xor = prim'xorInt8
  complement = prim'notInt8
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 8 = 0
    | otherwise = prim'shiftLInt8 x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 8 = if x < 0 then -1 else 0
    | otherwise = prim'shiftRInt8 x n
  unsafeShiftL = prim'shiftLInt8
  unsafeShiftR = prim'shiftRInt8
  rotateL !x !n =
    prim'narrowInt8
      ( prim'orInt
          (prim'shiftLInt (prim'andInt (prim'int8ToInt x) 0xff) (prim'andInt n 7))
          (prim'lshrWord (prim'andInt (prim'int8ToInt x) 0xff) (8 - prim'andInt n 7))
      )
  rotateR !x !n =
    prim'narrowInt8
      ( prim'orInt
          (prim'lshrWord (prim'andInt (prim'int8ToInt x) 0xff) (prim'andInt n 7))
          (prim'shiftLInt (prim'andInt (prim'int8ToInt x) 0xff) (8 - prim'andInt n 7))
      )
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 8 = False
    | otherwise = prim'andInt (prim'shiftRInt (prim'int8ToInt x) i) 1 /= 0
  popCount x = popCount64 (prim'andInt (prim'int8ToInt x) 0xff)
  bitSizeMaybe _ = Just 8
  bitSize _ = 8
  isSigned _ = True

instance FiniteBits Int8 where
  finiteBitSize _ = 8
  countLeadingZeros x = leadingZeros64 (prim'andInt (prim'int8ToInt x) 0xff) - 56
  countTrailingZeros x = if x == 0 then 8 else trailingZeros64 (prim'int8ToInt x)

instance Bits Int16 where
  (.&.) = prim'andInt16
  (.|.) = prim'orInt16
  xor = prim'xorInt16
  complement = prim'notInt16
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 16 = 0
    | otherwise = prim'shiftLInt16 x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 16 = if x < 0 then -1 else 0
    | otherwise = prim'shiftRInt16 x n
  unsafeShiftL = prim'shiftLInt16
  unsafeShiftR = prim'shiftRInt16
  rotateL !x !n =
    prim'narrowInt16
      ( prim'orInt
          (prim'shiftLInt (prim'andInt (prim'int16ToInt x) 0xffff) (prim'andInt n 15))
          (prim'lshrWord (prim'andInt (prim'int16ToInt x) 0xffff) (16 - prim'andInt n 15))
      )
  rotateR !x !n =
    prim'narrowInt16
      ( prim'orInt
          (prim'lshrWord (prim'andInt (prim'int16ToInt x) 0xffff) (prim'andInt n 15))
          (prim'shiftLInt (prim'andInt (prim'int16ToInt x) 0xffff) (16 - prim'andInt n 15))
      )
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 16 = False
    | otherwise = prim'andInt (prim'shiftRInt (prim'int16ToInt x) i) 1 /= 0
  popCount x = popCount64 (prim'andInt (prim'int16ToInt x) 0xffff)
  bitSizeMaybe _ = Just 16
  bitSize _ = 16
  isSigned _ = True

instance FiniteBits Int16 where
  finiteBitSize _ = 16
  countLeadingZeros x = leadingZeros64 (prim'andInt (prim'int16ToInt x) 0xffff) - 48
  countTrailingZeros x = if x == 0 then 16 else trailingZeros64 (prim'int16ToInt x)

instance Bits Int32 where
  (.&.) = prim'andInt32
  (.|.) = prim'orInt32
  xor = prim'xorInt32
  complement = prim'notInt32
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 32 = 0
    | otherwise = prim'shiftLInt32 x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 32 = if x < 0 then -1 else 0
    | otherwise = prim'shiftRInt32 x n
  unsafeShiftL = prim'shiftLInt32
  unsafeShiftR = prim'shiftRInt32
  rotateL !x !n =
    prim'narrowInt32
      ( prim'orInt
          (prim'shiftLInt (prim'andInt (prim'int32ToInt x) 0xffffffff) (prim'andInt n 31))
          (prim'lshrWord (prim'andInt (prim'int32ToInt x) 0xffffffff) (32 - prim'andInt n 31))
      )
  rotateR !x !n =
    prim'narrowInt32
      ( prim'orInt
          (prim'lshrWord (prim'andInt (prim'int32ToInt x) 0xffffffff) (prim'andInt n 31))
          (prim'shiftLInt (prim'andInt (prim'int32ToInt x) 0xffffffff) (32 - prim'andInt n 31))
      )
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 32 = False
    | otherwise = prim'andInt (prim'shiftRInt (prim'int32ToInt x) i) 1 /= 0
  popCount x = popCount64 (prim'andInt (prim'int32ToInt x) 0xffffffff)
  bitSizeMaybe _ = Just 32
  bitSize _ = 32
  isSigned _ = True

instance FiniteBits Int32 where
  finiteBitSize _ = 32
  countLeadingZeros x = leadingZeros64 (prim'andInt (prim'int32ToInt x) 0xffffffff) - 32
  countTrailingZeros x = if x == 0 then 32 else trailingZeros64 (prim'int32ToInt x)

instance Bits Int64 where
  (.&.) = prim'andInt64
  (.|.) = prim'orInt64
  xor = prim'xorInt64
  complement = prim'notInt64
  shiftL x n
    | n < 0 = prim'overflowError
    | n >= 64 = 0
    | otherwise = prim'shiftLInt64 x n
  shiftR x n
    | n < 0 = prim'overflowError
    | n >= 64 = if x < 0 then -1 else 0
    | otherwise = prim'shiftRInt64 x n
  unsafeShiftL = prim'shiftLInt64
  unsafeShiftR = prim'shiftRInt64
  rotateL !x !n =
    prim'narrowInt64
      ( prim'orInt
          (prim'shiftLInt (prim'int64ToInt x) (prim'andInt n 63))
          (prim'lshrWord (prim'lshrWord (prim'int64ToInt x) 1) (63 - prim'andInt n 63))
      )
  rotateR !x !n =
    prim'narrowInt64
      ( prim'orInt
          (prim'lshrWord (prim'int64ToInt x) (prim'andInt n 63))
          (prim'shiftLInt (prim'shiftLInt (prim'int64ToInt x) 1) (63 - prim'andInt n 63))
      )
  rotate x n = rotateL x n
  zeroBits = 0
  bit i = shiftL 1 i
  testBit x i
    | i < 0 = prim'overflowError
    | i >= 64 = False
    | otherwise = prim'andInt (prim'shiftRInt (prim'int64ToInt x) i) 1 /= 0
  popCount x = popCount64 (prim'int64ToInt x)
  bitSizeMaybe _ = Just 64
  bitSize _ = 64
  isSigned _ = True

instance FiniteBits Int64 where
  finiteBitSize _ = 64
  countLeadingZeros x = leadingZeros64 (prim'int64ToInt x)
  countTrailingZeros x = if x == 0 then 64 else trailingZeros64 (prim'int64ToInt x)

instance Bits a => Bits (Const a b) where
  Const x .&. Const y = Const (x .&. y)
  Const x .|. Const y = Const (x .|. y)
  xor (Const x) (Const y) = Const (xor x y)
  complement (Const x) = Const (complement x)
  shift (Const x) n = Const (shift x n)
  shiftL (Const x) n = Const (shiftL x n)
  shiftR (Const x) n = Const (shiftR x n)
  unsafeShiftL (Const x) n = Const (unsafeShiftL x n)
  unsafeShiftR (Const x) n = Const (unsafeShiftR x n)
  rotate (Const x) n = Const (rotate x n)
  rotateL (Const x) n = Const (rotateL x n)
  rotateR (Const x) n = Const (rotateR x n)
  setBit (Const x) n = Const (setBit x n)
  clearBit (Const x) n = Const (clearBit x n)
  complementBit (Const x) n = Const (complementBit x n)
  zeroBits = Const zeroBits
  bit n = Const (bit n)
  testBit (Const x) n = testBit x n
  popCount (Const x) = popCount x
  bitSizeMaybe (Const x) = bitSizeMaybe x
  bitSize (Const x) = bitSize x
  isSigned (Const x) = isSigned x

instance FiniteBits a => FiniteBits (Const a b) where
  finiteBitSize (Const x) = finiteBitSize x
  countLeadingZeros (Const x) = countLeadingZeros x
  countTrailingZeros (Const x) = countTrailingZeros x

instance Bits a => Bits (Identity a) where
  Identity x .&. Identity y = Identity (x .&. y)
  Identity x .|. Identity y = Identity (x .|. y)
  xor (Identity x) (Identity y) = Identity (xor x y)
  complement (Identity x) = Identity (complement x)
  shift (Identity x) n = Identity (shift x n)
  shiftL (Identity x) n = Identity (shiftL x n)
  shiftR (Identity x) n = Identity (shiftR x n)
  unsafeShiftL (Identity x) n = Identity (unsafeShiftL x n)
  unsafeShiftR (Identity x) n = Identity (unsafeShiftR x n)
  rotate (Identity x) n = Identity (rotate x n)
  rotateL (Identity x) n = Identity (rotateL x n)
  rotateR (Identity x) n = Identity (rotateR x n)
  setBit (Identity x) n = Identity (setBit x n)
  clearBit (Identity x) n = Identity (clearBit x n)
  complementBit (Identity x) n = Identity (complementBit x n)
  zeroBits = Identity zeroBits
  bit n = Identity (bit n)
  testBit (Identity x) n = testBit x n
  popCount (Identity x) = popCount x
  bitSizeMaybe (Identity x) = bitSizeMaybe x
  bitSize (Identity x) = bitSize x
  isSigned (Identity x) = isSigned x

instance FiniteBits a => FiniteBits (Identity a) where
  finiteBitSize (Identity x) = finiteBitSize x
  countLeadingZeros (Identity x) = countLeadingZeros x
  countTrailingZeros (Identity x) = countTrailingZeros x

instance Bits a => Bits (Down a) where
  Down x .&. Down y = Down (x .&. y)
  Down x .|. Down y = Down (x .|. y)
  xor (Down x) (Down y) = Down (xor x y)
  complement (Down x) = Down (complement x)
  shift (Down x) n = Down (shift x n)
  shiftL (Down x) n = Down (shiftL x n)
  shiftR (Down x) n = Down (shiftR x n)
  unsafeShiftL (Down x) n = Down (unsafeShiftL x n)
  unsafeShiftR (Down x) n = Down (unsafeShiftR x n)
  rotate (Down x) n = Down (rotate x n)
  rotateL (Down x) n = Down (rotateL x n)
  rotateR (Down x) n = Down (rotateR x n)
  setBit (Down x) n = Down (setBit x n)
  clearBit (Down x) n = Down (clearBit x n)
  complementBit (Down x) n = Down (complementBit x n)
  zeroBits = Down zeroBits
  bit n = Down (bit n)
  testBit (Down x) n = testBit x n
  popCount (Down x) = popCount x
  bitSizeMaybe (Down x) = bitSizeMaybe x
  bitSize (Down x) = bitSize x
  isSigned (Down x) = isSigned x

instance FiniteBits a => FiniteBits (Down a) where
  finiteBitSize (Down x) = finiteBitSize x
  countLeadingZeros (Down x) = countLeadingZeros x
  countTrailingZeros (Down x) = countTrailingZeros x
