-- Data.Ix (ADR 0069).
module Data.Ix (Ix (..)) where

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
