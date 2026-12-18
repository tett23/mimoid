{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- GHC.Exts (ADR 0049, ADR 0069, ADR 0120).
module GHC.Exts
  ( Any
  , Int (..)
  , Word (..)
  , Int#
  , Word#
  , Word32#
  , State#
  , MutableArray#
  , SmallMutableArray#
  , MutableByteArray#
  , realWorld#
  , (+#)
  , (-#)
  , (*#)
  , and#
  , or#
  , not#
  , eqWord#
  , uncheckedShiftL#
  , word2Int#
  , int2Word#
  , word32ToWord#
  , wordToWord32#
  , newArray#
  , readArray#
  , writeArray#
  , sizeofMutableArray#
  , copyMutableArray#
  , newSmallArray#
  , readSmallArray#
  , writeSmallArray#
  , newByteArray#
  , setByteArray#
  , copyMutableByteArray#
  , readWord32Array#
  , writeWord32Array#
  , unsafeCoerce#
  , IsList (..)
  , build
  , augment
  , inline
  ) where

import Unsafe.Coerce (unsafeCoerce)

data Any
data Int#
data Word#
type Word32# = Word#
data State# s
data MutableArray# s a
type SmallMutableArray# = MutableArray#
data MutableByteArray# s

prim'addInt :: Int# -> Int# -> Int#
prim'subInt :: Int# -> Int# -> Int#
prim'mulInt :: Int# -> Int# -> Int#
prim'ltInt :: Int# -> Int# -> Bool
prim'andInt :: Word# -> Word# -> Word#
prim'orInt :: Word# -> Word# -> Word#
prim'xorInt :: Word# -> Word# -> Word#
prim'shiftLInt :: Word# -> Int# -> Word#
prim'shiftRInt :: Word# -> Int# -> Word#
prim'eqInt :: Word# -> Word# -> Bool
prim'unsafeCoerce :: a -> b
prim'seq :: a -> b -> b
prim'runIO :: IO a -> a
prim'arrayNew :: Int# -> a -> IO (MutableArray# s a)
prim'arrayLen :: MutableArray# s a -> Int#
prim'arrayGet :: MutableArray# s a -> Int# -> a
prim'arraySet :: MutableArray# s a -> Int# -> a -> IO ()
prim'bytesNew :: Int# -> IO (MutableByteArray# s)
prim'bytesGet :: MutableByteArray# s -> Int# -> Int#
prim'bytesSet :: MutableByteArray# s -> Int# -> Int# -> IO ()
prim'bytesGetU32 :: MutableByteArray# s -> Int# -> Word32#
prim'bytesSetU32 :: MutableByteArray# s -> Int# -> Word32# -> IO ()
prim'bytesCopy :: MutableByteArray# s -> Int# -> MutableByteArray# s -> Int# -> Int# -> IO ()
prim'bytesFill :: MutableByteArray# s -> Int# -> Int# -> Int# -> IO ()

infixl 6 +#, -#
infixl 7 *#

{-# INLINE (+#) #-}
(+#) :: Int# -> Int# -> Int#
a +# b = prim'addInt a b

{-# INLINE (-#) #-}
(-#) :: Int# -> Int# -> Int#
a -# b = prim'subInt a b

{-# INLINE (*#) #-}
(*#) :: Int# -> Int# -> Int#
a *# b = prim'mulInt a b

{-# INLINE and# #-}
and# :: Word# -> Word# -> Word#
and# a b = prim'andInt a b

{-# INLINE or# #-}
or# :: Word# -> Word# -> Word#
or# a b = prim'orInt a b

{-# INLINE not# #-}
not# :: Word# -> Word#
not# w = prim'xorInt w (int2Word# (0# -# 1#))

{-# INLINE eqWord# #-}
eqWord# :: Word# -> Word# -> Int#
eqWord# a b = if prim'eqInt a b then 1# else 0#

{-# INLINE uncheckedShiftL# #-}
uncheckedShiftL# :: Word# -> Int# -> Word#
uncheckedShiftL# w n = prim'shiftLInt w n

{-# INLINE word2Int# #-}
word2Int# :: Word# -> Int#
word2Int# w = prim'unsafeCoerce w

{-# INLINE int2Word# #-}
int2Word# :: Int# -> Word#
int2Word# i = prim'unsafeCoerce i

{-# INLINE wordToWord32# #-}
wordToWord32# :: Word# -> Word32#
wordToWord32# w = prim'andInt w 0xffffffff##

{-# INLINE word32ToWord# #-}
word32ToWord# :: Word32# -> Word#
word32ToWord# w = w

{-# INLINE realWorld# #-}
realWorld# :: State# s
realWorld# = prim'unsafeCoerce ()

{-# INLINE unsafeCoerce# #-}
unsafeCoerce# :: a -> b
unsafeCoerce# = prim'unsafeCoerce

{-# INLINE newArray# #-}
newArray# :: Int# -> a -> State# s -> (# State# s, MutableArray# s a #)
newArray# n x s =
  let arr = prim'runIO (prim'arrayNew n x)
   in prim'seq arr (# s, arr #)

{-# INLINE readArray# #-}
readArray# :: MutableArray# s a -> Int# -> State# s -> (# State# s, a #)
readArray# arr i s = (# s, prim'arrayGet arr i #)

{-# INLINE writeArray# #-}
writeArray# :: MutableArray# s a -> Int# -> a -> State# s -> State# s
writeArray# arr i x s = prim'seq (prim'runIO (prim'arraySet arr i x)) s

sizeofMutableArray# :: MutableArray# s a -> Int#
sizeofMutableArray# = prim'arrayLen

copyMutableArray# :: MutableArray# s a -> Int# -> MutableArray# s a -> Int# -> Int# -> State# s -> State# s
copyMutableArray# src soff dst doff len s = go 0# s
  where
    go i st =
      if prim'ltInt i len
        then
          let v = prim'arrayGet src (soff +# i)
           in prim'seq (prim'runIO (prim'arraySet dst (doff +# i) v)) (go (i +# 1#) st)
        else st

{-# INLINE newSmallArray# #-}
newSmallArray# :: Int# -> a -> State# s -> (# State# s, SmallMutableArray# s a #)
newSmallArray# = newArray#

{-# INLINE readSmallArray# #-}
readSmallArray# :: SmallMutableArray# s a -> Int# -> State# s -> (# State# s, a #)
readSmallArray# = readArray#

{-# INLINE writeSmallArray# #-}
writeSmallArray# :: SmallMutableArray# s a -> Int# -> a -> State# s -> State# s
writeSmallArray# = writeArray#

{-# INLINE newByteArray# #-}
newByteArray# :: Int# -> State# s -> (# State# s, MutableByteArray# s #)
newByteArray# n s =
  let ba = prim'runIO (prim'bytesNew n)
   in prim'seq ba (# s, ba #)

{-# INLINE setByteArray# #-}
setByteArray# :: MutableByteArray# s -> Int# -> Int# -> Int# -> State# s -> State# s
setByteArray# ba off len val s = prim'seq (prim'runIO (prim'bytesFill ba off len val)) s

{-# INLINE copyMutableByteArray# #-}
copyMutableByteArray# :: MutableByteArray# s -> Int# -> MutableByteArray# s -> Int# -> Int# -> State# s -> State# s
copyMutableByteArray# src soff dst doff len s = prim'seq (prim'runIO (prim'bytesCopy dst doff src soff len)) s

{-# INLINE readWord32Array# #-}
readWord32Array# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Word32# #)
readWord32Array# ba i s = (# s, prim'bytesGetU32 ba i #)

{-# INLINE writeWord32Array# #-}
writeWord32Array# :: MutableByteArray# s -> Int# -> Word32# -> State# s -> State# s
writeWord32Array# ba i w32 s = prim'seq (prim'runIO (prim'bytesSetU32 ba i w32)) s

class IsList l where
  fromList :: [a] -> l
  fromListN :: Int -> [a] -> l
  toList :: l -> [a]
  fromListN _ = fromList

instance IsList [a] where
  fromList xs = unsafeCoerce xs
  toList xs = unsafeCoerce xs

build :: (forall b. (a -> b -> b) -> b -> b) -> [a]
build g = g (:) []

augment :: (forall b. (a -> b -> b) -> b -> b) -> [a] -> [a]
augment g xs = g (:) xs

{-# INLINE inline #-}
inline :: a -> a
inline x = x
