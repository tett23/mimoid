{-# LANGUAGE FlexibleContexts, MagicHash, UnboxedTuples, UndecidableInstances #-}
-- How `Data.Vector.Unboxed` and `Data.Vector.Unboxed.Mutable` keep their elements (ADR 0206): the
-- numbers in arrays of bytes, and a pair in two arrays. Every write evaluates the element.
module Data.Vector.Internal.Unboxed where

import Data.Complex (Complex (..))
import Data.Functor.Compose (Compose (..))
import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))
import Data.Monoid (All (..), Alt (..), Any (..), Dual (..), Product (..), Sum (..))
import Data.Ord (Down (..))
import Data.Semigroup (Arg (..), First (..), Last (..), Max (..), Min (..), WrappedMonoid (..))
import GHC.Exts hiding (Any)
import GHC.Int (Int16, Int32, Int64, Int8)
import GHC.Internal.FixedWidth
import GHC.Word (Word16, Word32, Word64, Word8)

prim'unsafeCoerce :: a -> b

-- The arrays of the elements. The parts of a pair can start at different places, because
-- `Data.Vector.Unboxed.Mutable.zip` does not copy: each has the offset of its first element.
data Rep s = Bytes (MutableByteArray# s) | Pair !Int (Rep s) !Int (Rep s) | NoRep

-- The `Rep` of elements of the type `a`.
newtype Store s a = Store (Rep s)

-- The offset of the first element, the length and the elements. Nothing writes to the arrays of a
-- `Vector`, except for the functions that vector calls unsafe.
data Vector a = Vector !Int !Int (Rep RealWorld)

data MVector s a = MVector !Int !Int (Rep s)

-- The types of the elements. The offsets and the lengths count elements.
class Unbox a where
  -- The elements are zeros.
  newU :: Int -> State# s -> (# State# s, Store s a #)
  readU :: Store s a -> Int -> State# s -> (# State# s, a #)
  writeU :: Store s a -> Int -> a -> State# s -> State# s
  -- `copyU to i from j n`; the two may overlap.
  copyU :: Store s a -> Int -> Store s a -> Int -> Int -> State# s -> State# s

newBytes :: Int# -> State# s -> (# State# s, Store s a #)
newBytes n s = case newByteArray# n s of
  (# s1, a #) -> case setByteArray# a 0# n 0# s1 of s2 -> (# s2, Store (Bytes a) #)

copyBytes :: Int# -> Store s a -> Int -> Store s a -> Int -> Int -> State# s -> State# s
copyBytes w (Store (Bytes a)) (I# i) (Store (Bytes b)) (I# j) (I# n) s =
  copyMutableByteArray# b (j *# w) a (i *# w) (n *# w) s

instance Unbox Int where
  newU (I# n) = newBytes (n *# 8#)
  readU (Store (Bytes a)) (I# i) s = case readIntArray# a i s of (# s1, x #) -> (# s1, I# x #)
  writeU (Store (Bytes a)) (I# i) (I# x) s = writeIntArray# a i x s
  copyU = copyBytes 8#

instance Unbox Int8 where
  newU (I# n) = newBytes (n *# 1#)
  readU (Store (Bytes a)) (I# i) s = case readInt8Array# a i s of (# s1, x #) -> (# s1, I8# x #)
  writeU (Store (Bytes a)) (I# i) (I8# x) s = writeInt8Array# a i x s
  copyU = copyBytes 1#

instance Unbox Int16 where
  newU (I# n) = newBytes (n *# 2#)
  readU (Store (Bytes a)) (I# i) s = case readInt16Array# a i s of (# s1, x #) -> (# s1, I16# x #)
  writeU (Store (Bytes a)) (I# i) (I16# x) s = writeInt16Array# a i x s
  copyU = copyBytes 2#

instance Unbox Int32 where
  newU (I# n) = newBytes (n *# 4#)
  readU (Store (Bytes a)) (I# i) s = case readInt32Array# a i s of (# s1, x #) -> (# s1, I32# x #)
  writeU (Store (Bytes a)) (I# i) (I32# x) s = writeInt32Array# a i x s
  copyU = copyBytes 4#

instance Unbox Int64 where
  newU (I# n) = newBytes (n *# 8#)
  readU (Store (Bytes a)) (I# i) s = case readInt64Array# a i s of (# s1, x #) -> (# s1, I64# x #)
  writeU (Store (Bytes a)) (I# i) (I64# x) s = writeInt64Array# a i x s
  copyU = copyBytes 8#

instance Unbox Word where
  newU (I# n) = newBytes (n *# 8#)
  readU (Store (Bytes a)) (I# i) s = case readWordArray# a i s of (# s1, x #) -> (# s1, W# x #)
  writeU (Store (Bytes a)) (I# i) (W# x) s = writeWordArray# a i x s
  copyU = copyBytes 8#

instance Unbox Word8 where
  newU (I# n) = newBytes (n *# 1#)
  readU (Store (Bytes a)) (I# i) s = case readWord8Array# a i s of (# s1, x #) -> (# s1, W8# x #)
  writeU (Store (Bytes a)) (I# i) (W8# x) s = writeWord8Array# a i x s
  copyU = copyBytes 1#

instance Unbox Word16 where
  newU (I# n) = newBytes (n *# 2#)
  readU (Store (Bytes a)) (I# i) s = case readWord16Array# a i s of (# s1, x #) -> (# s1, W16# x #)
  writeU (Store (Bytes a)) (I# i) (W16# x) s = writeWord16Array# a i x s
  copyU = copyBytes 2#

instance Unbox Word32 where
  newU (I# n) = newBytes (n *# 4#)
  readU (Store (Bytes a)) (I# i) s = case readWord32Array# a i s of (# s1, x #) -> (# s1, W32# x #)
  writeU (Store (Bytes a)) (I# i) (W32# x) s = writeWord32Array# a i x s
  copyU = copyBytes 4#

instance Unbox Word64 where
  newU (I# n) = newBytes (n *# 8#)
  readU (Store (Bytes a)) (I# i) s = case readWord64Array# a i s of (# s1, x #) -> (# s1, W64# x #)
  writeU (Store (Bytes a)) (I# i) (W64# x) s = writeWord64Array# a i x s
  copyU = copyBytes 8#

instance Unbox Float where
  newU (I# n) = newBytes (n *# 4#)
  readU (Store (Bytes a)) (I# i) s = case readFloatArray# a i s of (# s1, x #) -> (# s1, F# x #)
  writeU (Store (Bytes a)) (I# i) (F# x) s = writeFloatArray# a i x s
  copyU = copyBytes 4#

instance Unbox Double where
  newU (I# n) = newBytes (n *# 8#)
  readU (Store (Bytes a)) (I# i) s = case readDoubleArray# a i s of (# s1, x #) -> (# s1, D# x #)
  writeU (Store (Bytes a)) (I# i) (D# x) s = writeDoubleArray# a i x s
  copyU = copyBytes 8#

instance Unbox Char where
  newU (I# n) = newBytes (n *# 4#)
  readU (Store (Bytes a)) (I# i) s = case readWideCharArray# a i s of (# s1, x #) -> (# s1, C# x #)
  writeU (Store (Bytes a)) (I# i) (C# x) s = writeWideCharArray# a i x s
  copyU = copyBytes 4#

-- The elements of the second type are kept as those of the first.
inner :: (a -> b) -> Store s b -> Store s a
inner _ (Store r) = Store r

outer :: (a -> b) -> Store s a -> Store s b
outer _ (Store r) = Store r

newAs :: Unbox a => (a -> b) -> Int -> State# s -> (# State# s, Store s b #)
newAs f n s = case newU n s of (# s1, r #) -> (# s1, outer f r #)

readAs :: Unbox a => (a -> b) -> Store s b -> Int -> State# s -> (# State# s, b #)
readAs f r i s = case readU (inner f r) i s of (# s1, x #) -> (# s1, f x #)

copyAs :: Unbox a => (a -> b) -> Store s b -> Int -> Store s b -> Int -> Int -> State# s -> State# s
copyAs f to i from j n = copyU (inner f to) i (inner f from) j n

-- As in vector, a `Bool` takes a byte.
instance Unbox Bool where
  newU = newAs toBool
  readU = readAs toBool
  writeU r i x = writeU (inner toBool r) i (if x then 1 else 0)
  copyU = copyAs toBool

toBool :: Word8 -> Bool
toBool w = w /= 0

instance Unbox () where
  newU _ s = (# s, Store NoRep #)
  readU _ _ s = (# s, () #)
  writeU _ _ () s = s
  copyU _ _ _ _ _ s = s

instance (Unbox a, Unbox b) => Unbox (a, b) where
  newU n s = case newU n s of
    (# s1, a #) -> case newU n s1 of (# s2, b #) -> (# s2, pair 0 a 0 b #)
  readU r i s = case firsts r of
    (# o, a #) -> case readU a (o + i) s of
      (# s1, x #) -> case seconds r of
        (# p, b #) -> case readU b (p + i) s1 of (# s2, y #) -> (# s2, (x, y) #)
  writeU r i (x, y) s = case firsts r of
    (# o, a #) -> case writeU a (o + i) x s of
      s1 -> case seconds r of (# p, b #) -> writeU b (p + i) y s1
  copyU r i q j n s = case firsts r of
    (# o, a #) -> case firsts q of
      (# o', a' #) -> case copyU a (o + i) a' (o' + j) n s of
        s1 -> case seconds r of
          (# p, b #) -> case seconds q of (# p', b' #) -> copyU b (p + i) b' (p' + j) n s1

pair :: Int -> Store s a -> Int -> Store s b -> Store s (a, b)
pair o (Store a) p (Store b) = Store (Pair o a p b)

firsts :: Store s (a, b) -> (# Int, Store s a #)
firsts (Store (Pair o a _ _)) = (# o, Store a #)

seconds :: Store s (a, b) -> (# Int, Store s b #)
seconds (Store (Pair _ _ p b)) = (# p, Store b #)

instance (Unbox a, Unbox b, Unbox c) => Unbox (a, b, c) where
  newU = newAs from3
  readU = readAs from3
  writeU r i (a, b, c) = writeU (inner from3 r) i (a, (b, c))
  copyU = copyAs from3

from3 :: (a, (b, c)) -> (a, b, c)
from3 (a, (b, c)) = (a, b, c)

instance (Unbox a, Unbox b, Unbox c, Unbox d) => Unbox (a, b, c, d) where
  newU = newAs from4
  readU = readAs from4
  writeU r i (a, b, c, d) = writeU (inner from4 r) i (a, (b, c, d))
  copyU = copyAs from4

from4 :: (a, (b, c, d)) -> (a, b, c, d)
from4 (a, (b, c, d)) = (a, b, c, d)

instance (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e) => Unbox (a, b, c, d, e) where
  newU = newAs from5
  readU = readAs from5
  writeU r i (a, b, c, d, e) = writeU (inner from5 r) i (a, (b, c, d, e))
  copyU = copyAs from5

from5 :: (a, (b, c, d, e)) -> (a, b, c, d, e)
from5 (a, (b, c, d, e)) = (a, b, c, d, e)

instance (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e, Unbox f) => Unbox (a, b, c, d, e, f) where
  newU = newAs from6
  readU = readAs from6
  writeU r i (a, b, c, d, e, f) = writeU (inner from6 r) i (a, (b, c, d, e, f))
  copyU = copyAs from6

from6 :: (a, (b, c, d, e, f)) -> (a, b, c, d, e, f)
from6 (a, (b, c, d, e, f)) = (a, b, c, d, e, f)

instance Unbox a => Unbox (Complex a) where
  newU = newAs toComplex
  readU = readAs toComplex
  writeU r i (x :+ y) = writeU (inner toComplex r) i (x, y)
  copyU = copyAs toComplex

toComplex :: (a, a) -> Complex a
toComplex (x, y) = x :+ y

instance (Unbox a, Unbox b) => Unbox (Arg a b) where
  newU = newAs toArg
  readU = readAs toArg
  writeU r i (Arg x y) = writeU (inner toArg r) i (x, y)
  copyU = copyAs toArg

toArg :: (a, b) -> Arg a b
toArg (x, y) = Arg x y

instance Unbox a => Unbox (Identity a) where
  newU = newAs Identity
  readU = readAs Identity
  writeU r i (Identity x) = writeU (inner Identity r) i x
  copyU = copyAs Identity

instance Unbox a => Unbox (Down a) where
  newU = newAs Down
  readU = readAs Down
  writeU r i (Down x) = writeU (inner Down r) i x
  copyU = copyAs Down

instance Unbox a => Unbox (Dual a) where
  newU = newAs Dual
  readU = readAs Dual
  writeU r i (Dual x) = writeU (inner Dual r) i x
  copyU = copyAs Dual

instance Unbox a => Unbox (Sum a) where
  newU = newAs Sum
  readU = readAs Sum
  writeU r i (Sum x) = writeU (inner Sum r) i x
  copyU = copyAs Sum

instance Unbox a => Unbox (Product a) where
  newU = newAs Product
  readU = readAs Product
  writeU r i (Product x) = writeU (inner Product r) i x
  copyU = copyAs Product

instance Unbox a => Unbox (Min a) where
  newU = newAs Min
  readU = readAs Min
  writeU r i (Min x) = writeU (inner Min r) i x
  copyU = copyAs Min

instance Unbox a => Unbox (Max a) where
  newU = newAs Max
  readU = readAs Max
  writeU r i (Max x) = writeU (inner Max r) i x
  copyU = copyAs Max

instance Unbox a => Unbox (First a) where
  newU = newAs First
  readU = readAs First
  writeU r i (First x) = writeU (inner First r) i x
  copyU = copyAs First

instance Unbox a => Unbox (Last a) where
  newU = newAs Last
  readU = readAs Last
  writeU r i (Last x) = writeU (inner Last r) i x
  copyU = copyAs Last

instance Unbox a => Unbox (WrappedMonoid a) where
  newU = newAs WrapMonoid
  readU = readAs WrapMonoid
  writeU r i (WrapMonoid x) = writeU (inner WrapMonoid r) i x
  copyU = copyAs WrapMonoid

instance Unbox All where
  newU = newAs All
  readU = readAs All
  writeU r i (All x) = writeU (inner All r) i x
  copyU = copyAs All

instance Unbox Any where
  newU = newAs Any
  readU = readAs Any
  writeU r i (Any x) = writeU (inner Any r) i x
  copyU = copyAs Any

instance Unbox a => Unbox (Const a b) where
  newU = newAs Const
  readU = readAs Const
  writeU r i (Const x) = writeU (inner Const r) i x
  copyU = copyAs Const

instance Unbox (f a) => Unbox (Alt f a) where
  newU = newAs Alt
  readU = readAs Alt
  writeU r i (Alt x) = writeU (inner Alt r) i x
  copyU = copyAs Alt

instance Unbox (f (g a)) => Unbox (Compose f g a) where
  newU = newAs Compose
  readU = readAs Compose
  writeU r i (Compose x) = writeU (inner Compose r) i x
  copyU = copyAs Compose

-- The functions that the templates use ----------------------------------------------------

evalElement :: a -> ()
evalElement x = x `seq` ()
{-# INLINE evalElement #-}

store :: MVector s a -> Store s a
store (MVector _ _ r) = Store r

-- A vector is read with the functions for the mutable ones.
mutable :: Vector a -> MVector s a
mutable (Vector o n r) = MVector o n (prim'unsafeCoerce r)

newM :: Unbox a => Int -> State# s -> (# State# s, MVector s a #)
newM n s = case newU n s of (# s1, r #) -> (# s1, fromStore n r #)

fromStore :: Int -> Store s a -> MVector s a
fromStore n (Store r) = MVector 0 n r

readM :: Unbox a => MVector s a -> Int -> State# s -> (# State# s, a #)
readM (MVector o _ r) i = readU (Store r) (o + i)
{-# INLINE readM #-}

writeM :: Unbox a => MVector s a -> Int -> a -> State# s -> State# s
writeM (MVector o _ r) i x = writeU (Store r) (o + i) x
{-# INLINE writeM #-}

lengthM :: MVector s a -> Int
lengthM (MVector _ n _) = n

sliceM :: Int -> Int -> MVector s a -> MVector s a
sliceM i n (MVector o _ r) = MVector (o + i) n r

overlapsM :: MVector s a -> MVector s a -> Bool
overlapsM (MVector o m a) (MVector p n b) = go o a p b
  where
    go i (Bytes x) j (Bytes y) =
      isTrue# (sameMutableByteArray# x y) && ((i >= j && i < j + n) || (j >= i && j < i + m))
    go i (Pair k x l y) j (Pair k' x' l' y') = go (i + k) x (j + k') x' || go (i + l) y (j + l') y'
    go _ _ _ _ = False

moveM :: Unbox a => MVector s a -> MVector s a -> State# s -> State# s
moveM to from = copyU (store to) (offset to) (store from) (offset from) (lengthM to)

offset :: MVector s a -> Int
offset (MVector o _ _) = o

-- Numbers keep nothing alive.
clearM :: MVector s a -> State# s -> State# s
clearM _ s = s

freezeM :: MVector s a -> State# s -> (# State# s, Vector a #)
freezeM (MVector o n r) s = (# s, Vector o n (prim'unsafeCoerce r) #)

thawM :: Vector a -> State# s -> (# State# s, MVector s a #)
thawM v s = (# s, mutable v #)

copyM :: Unbox a => MVector s a -> Int -> Vector a -> State# s -> State# s
copyM m i v = case mutable v of
  w -> copyU (store m) (offset m + i) (store w) (offset w) (lengthM w)

at :: Unbox a => Vector a -> Int -> (# a #)
at (Vector o _ r) (I# i) = case readU (Store r) (o + I# i) realWorld# of (# _, x #) -> (# x #)
{-# INLINE at #-}

length :: Vector a -> Int
length (Vector _ n _) = n

unsafeSlice :: Int -> Int -> Vector a -> Vector a
unsafeSlice i n (Vector o _ r) = Vector (o + i) n r

-- `zip` and `unzip` share the arrays.
zipM :: MVector s a -> MVector s b -> MVector s (a, b)
zipM (MVector o m a) (MVector p n b) = MVector 0 (min m n) (Pair o a p b)

unzipM :: MVector s (a, b) -> (MVector s a, MVector s b)
unzipM (MVector i n (Pair o a p b)) = (MVector (i + o) n a, MVector (i + p) n b)

innerM :: (a -> b) -> MVector s b -> MVector s a
innerM _ (MVector o n r) = MVector o n r

outerM :: (a -> b) -> MVector s a -> MVector s b
outerM _ (MVector o n r) = MVector o n r
