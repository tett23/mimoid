-- Data.Ix (ADR 0069, ADR 0173, ADR 0175).
module Data.Ix (Ix (..)) where

import GHC.Int (Int16, Int32, Int64, Int8)
import GHC.Word (Word16, Word32, Word64, Word8)

prim'wordToInt :: Word -> Int
prim'word8ToInt :: Word8 -> Int
prim'word16ToInt :: Word16 -> Int
prim'word32ToInt :: Word32 -> Int
prim'word64ToInt :: Word64 -> Int
prim'int8ToInt :: Int8 -> Int
prim'int16ToInt :: Int16 -> Int
prim'int32ToInt :: Int32 -> Int
prim'int64ToInt :: Int64 -> Int

class Ord a => Ix a where
  range :: (a, a) -> [a]
  index :: (a, a) -> a -> Int
  unsafeIndex :: (a, a) -> a -> Int
  inRange :: (a, a) -> a -> Bool
  rangeSize :: (a, a) -> Int
  unsafeRangeSize :: (a, a) -> Int

  unsafeIndex = index
  rangeSize b@(l, h) = if inRange b h then unsafeIndex b h + 1 else 0
  unsafeRangeSize b@(_, h) = unsafeIndex b h + 1

instance Ix Int where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = i - m
    | otherwise = error "Data.Ix.index: Int out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Integer where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = fromInteger (i - m)
    | otherwise = error "Data.Ix.index: Integer out of range"
  inRange (m, n) i = m <= i && i <= n

-- The difference of two values may not fit in their type, so it is taken as an Int.
instance Ix Word where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = prim'wordToInt i - prim'wordToInt m
    | otherwise = error "Data.Ix.index: Word out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Word8 where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = prim'word8ToInt i - prim'word8ToInt m
    | otherwise = error "Data.Ix.index: Word8 out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Word16 where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = prim'word16ToInt i - prim'word16ToInt m
    | otherwise = error "Data.Ix.index: Word16 out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Word32 where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = prim'word32ToInt i - prim'word32ToInt m
    | otherwise = error "Data.Ix.index: Word32 out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Word64 where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = prim'word64ToInt i - prim'word64ToInt m
    | otherwise = error "Data.Ix.index: Word64 out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Int8 where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = prim'int8ToInt i - prim'int8ToInt m
    | otherwise = error "Data.Ix.index: Int8 out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Int16 where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = prim'int16ToInt i - prim'int16ToInt m
    | otherwise = error "Data.Ix.index: Int16 out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Int32 where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = prim'int32ToInt i - prim'int32ToInt m
    | otherwise = error "Data.Ix.index: Int32 out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Int64 where
  range (m, n) = [m .. n]
  index b@(m, _) i
    | inRange b i = prim'int64ToInt i - prim'int64ToInt m
    | otherwise = error "Data.Ix.index: Int64 out of range"
  inRange (m, n) i = m <= i && i <= n

instance Ix Char where
  range (m, n) = [m .. n]
  index b@(m, _) c
    | inRange b c = fromEnum c - fromEnum m
    | otherwise = error "Data.Ix.index: Char out of range"
  inRange (m, n) c = m <= c && c <= n

instance Ix Bool where
  range (m, n) = [m .. n]
  index b@(m, _) x
    | inRange b x = fromEnum x - fromEnum m
    | otherwise = error "Data.Ix.index: Bool out of range"
  inRange (m, n) x = m <= x && x <= n

instance Ix () where
  range ((), ()) = [()]
  index ((), ()) () = 0
  inRange ((), ()) () = True

instance (Ix a, Ix b) => Ix (a, b) where
  range ((l1, l2), (u1, u2)) = [ (i1, i2) | i1 <- range (l1, u1), i2 <- range (l2, u2) ]
  index ((l1, l2), (u1, u2)) (i1, i2) = index (l1, u1) i1 * rangeSize (l2, u2) + index (l2, u2) i2
  inRange ((l1, l2), (u1, u2)) (i1, i2) = inRange (l1, u1) i1 && inRange (l2, u2) i2

instance (Ix a, Ix b, Ix c) => Ix (a, b, c) where
  range ((l1, l2, l3), (u1, u2, u3)) =
    [ (i1, i2, i3) | i1 <- range (l1, u1), i2 <- range (l2, u2), i3 <- range (l3, u3) ]
  index ((l1, l2, l3), (u1, u2, u3)) (i1, i2, i3) =
    index (l3, u3) i3 + rangeSize (l3, u3) * (index (l2, u2) i2 + rangeSize (l2, u2) * index (l1, u1) i1)
  inRange ((l1, l2, l3), (u1, u2, u3)) (i1, i2, i3) =
    inRange (l1, u1) i1 && inRange (l2, u2) i2 && inRange (l3, u3) i3
