{-# LANGUAGE MagicHash, UnboxedTuples #-}
-- How `Data.Vector` and `Data.Vector.Mutable` keep their elements (ADR 0206). Neither exports the
-- constructors.
module Data.Vector.Internal.Boxed where

import GHC.Exts

-- The offset of the first element, the length and the elements.
data Vector a = Vector !Int !Int (Array# a)

data MVector s a = MVector !Int !Int (MutableArray# s a)

uninitialised :: a
uninitialised = error "Data.Vector.Mutable: uninitialised element. If you are trying to compact a vector, use the 'Data.Vector.force' function to remove uninitialised elements from the underlying array."

-- What a write does with the element before it.
evalElement :: a -> ()
evalElement _ = ()
{-# INLINE evalElement #-}

-- The length must not be negative.
newM :: Int -> State# s -> (# State# s, MVector s a #)
newM n@(I# n#) s = case newArray# n# uninitialised s of
  (# s1, a #) -> (# s1, MVector 0 n a #)

readM :: MVector s a -> Int -> State# s -> (# State# s, a #)
readM (MVector (I# o) _ a) (I# i) s = readArray# a (o +# i) s
{-# INLINE readM #-}

writeM :: MVector s a -> Int -> a -> State# s -> State# s
writeM (MVector (I# o) _ a) (I# i) x s = writeArray# a (o +# i) x s
{-# INLINE writeM #-}

lengthM :: MVector s a -> Int
lengthM (MVector _ n _) = n

sliceM :: Int -> Int -> MVector s a -> MVector s a
sliceM i n (MVector o _ a) = MVector (o + i) n a

-- Whether an element is in both.
overlapsM :: MVector s a -> MVector s a -> Bool
overlapsM (MVector o m a) (MVector p n b) =
  isTrue# (sameMutableArray# a b) && ((o >= p && o < p + n) || (p >= o && p < o + m))

-- Copies the second to the first, which has the same length. The two may overlap.
moveM :: MVector s a -> MVector s a -> State# s -> State# s
moveM (MVector (I# o) (I# n) a) (MVector (I# p) _ b) s = copyMutableArray# b p a o n s

-- Forgets the elements.
clearM :: MVector s a -> State# s -> State# s
clearM m = go 0
  where
    go i s
      | i >= lengthM m = s
      | otherwise = case writeM m i uninitialised s of s1 -> go (i + 1) s1

freezeM :: MVector s a -> State# s -> (# State# s, Vector a #)
freezeM (MVector o n a) s = case unsafeFreezeArray# a s of
  (# s1, b #) -> (# s1, Vector o n b #)

thawM :: Vector a -> State# s -> (# State# s, MVector s a #)
thawM (Vector o n a) s = case unsafeThawArray# a s of
  (# s1, b #) -> (# s1, MVector o n b #)

-- Writes all elements of the vector from the index `i` of the mutable one.
copyM :: MVector s a -> Int -> Vector a -> State# s -> State# s
copyM (MVector (I# o) _ a) (I# i) (Vector (I# p) (I# n) b) s = copyArray# b p a (o +# i) n s

-- The element is taken now, but not evaluated.
at :: Vector a -> Int -> (# a #)
at (Vector (I# o) _ a) (I# i) = indexArray# a (o +# i)
{-# INLINE at #-}

length :: Vector a -> Int
length (Vector _ n _) = n

unsafeSlice :: Int -> Int -> Vector a -> Vector a
unsafeSlice i n (Vector o _ a) = Vector (o + i) n a
