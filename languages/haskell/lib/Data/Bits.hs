-- Bit operations on Int (ADR 0049, ADR 0069).
module Data.Bits
  ( (.&.)
  , (.|.)
  , xor
  , shiftL
  , shiftR
  , unsafeShiftL
  , unsafeShiftR
  , bit
  , testBit
  , setBit
  , clearBit
  , complementBit
  , popCount
  , finiteBitSize
  , bitSizeMaybe
  , rotateL
  , rotateR
  , complement
  ) where

prim'andInt, prim'orInt, prim'xorInt, prim'shiftLInt, prim'shiftRInt :: Int -> Int -> Int

(.&.), (.|.), xor :: Int -> Int -> Int
(.&.) a b = prim'andInt a b
(.|.) a b = prim'orInt a b
xor a b = prim'xorInt a b

shiftL, shiftR :: Int -> Int -> Int
shiftL a n = if n >= 64 || n < 0 then 0 else prim'shiftLInt a n
shiftR a n = if n >= 64 || n < 0 then (if a < 0 then -1 else 0) else prim'shiftRInt a n

unsafeShiftL, unsafeShiftR :: Int -> Int -> Int
unsafeShiftL a n = prim'shiftLInt a n
unsafeShiftR a n = prim'shiftRInt a n

complement :: Int -> Int
complement a = xor a (-1)

bit :: Int -> Int
bit i = shiftL 1 i

testBit :: Int -> Int -> Bool
testBit x i = (x .&. bit i) /= 0

setBit :: Int -> Int -> Int
setBit x i = x .|. bit i

clearBit :: Int -> Int -> Int
clearBit x i = x .&. complement (bit i)

complementBit :: Int -> Int -> Int
complementBit x i = xor x (bit i)

finiteBitSize :: Int -> Int
finiteBitSize _ = 64

bitSizeMaybe :: Int -> Maybe Int
bitSizeMaybe _ = Just 64

popCount :: Int -> Int
popCount x = go 0 0
  where
    go i acc
      | i >= 64 = acc
      | testBit x i = go (i + 1) (acc + 1)
      | otherwise = go (i + 1) acc

rotateL :: Int -> Int -> Int
rotateL x i =
  let n = i `mod` 64
  in if n == 0 then x else (unsafeShiftL x n) .|. ((unsafeShiftR x (64 - n)) .&. (unsafeShiftL 1 n - 1))

rotateR :: Int -> Int -> Int
rotateR x i = rotateL x (64 - (i `mod` 64))
