{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
{-# LANGUAGE CPP #-}
-- GHC.Exts (ADR 0049, ADR 0069, ADR 0120, ADR 0132).
module GHC.Exts
  ( Any
  , IsString (..)
  , Int (..)
  , Word (..)
  , Int#
  , Word#
  , Word8#
  , Word32#
  , State#
  , RealWorld
  , Addr# (..)
  , Ptr (..)
  , ByteArray#
  , MutableArray#
  , SmallMutableArray#
  , MutableByteArray#
  , realWorld#
  , nullAddr#
#ifdef MIMOID_FFI
  , FunPtr (..)
  , rawAddr#
  , addrToInt#
  , ffiUncaught#
  , emptySlots#
#endif
  , (+#)
  , (-#)
  , (*#)
  , (<#)
  , (<=#)
  , (==#)
  , (>=#)
  , and#
  , or#
  , not#
  , eqWord#
  , ltWord#
  , isTrue#
  , uncheckedShiftL#
  , uncheckedShiftRL#
  , word2Int#
  , int2Word#
  , word8ToWord#
  , wordToWord8#
  , word32ToWord#
  , wordToWord32#
  , plusAddr#
  , minusAddr#
  , readIntOffAddr#
  , writeIntOffAddr#
  , readAddrOffAddr#
  , writeAddrOffAddr#
  , readWord8OffAddr#
  , writeWord8OffAddr#
  , copyAddrToAddrNonOverlapping#
  , copyByteArrayToAddr#
  , indexWord8Array#
  , sizeofByteArray#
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
  , keepAlive#
  , unsafeCoerce#
  , IsList (..)
  , build
  , augment
  , inline
  , Bool (..)
  , Char
  , Constraint
  , Double
  , Down (..)
  , Float
  , Ordering (..)
  , coerce
  , seq
  ) where

import Data.Coerce (coerce)
import Data.Ord (Down (..))
import Data.Kind (Constraint)
import GHC.Prim (RealWorld, State#)
import Data.String (IsString (..))

data Any
data Int#
data Word#
type Word8# = Word#
type Word32# = Word#
data ByteArray#
data MutableArray# s a
type SmallMutableArray# = MutableArray#
data MutableByteArray# s
data Addr# = Addr# (MutableByteArray# RealWorld) (MutableArray# RealWorld Any) Int#
newtype Ptr a = Ptr Addr#
#ifdef MIMOID_FFI
newtype FunPtr a = FunPtr Addr#
#endif

prim'addInt :: Int# -> Int# -> Int#
prim'subInt :: Int# -> Int# -> Int#
prim'mulInt :: Int# -> Int# -> Int#
prim'ltInt :: Int# -> Int# -> Bool
prim'leInt :: Int# -> Int# -> Bool
prim'geInt :: Int# -> Int# -> Bool
prim'andInt :: Word# -> Word# -> Word#
prim'orInt :: Word# -> Word# -> Word#
prim'xorInt :: Word# -> Word# -> Word#
prim'shiftLInt :: Word# -> Int# -> Word#
prim'shiftRInt :: Word# -> Int# -> Word#
prim'lshrWord :: Word# -> Int# -> Word#
prim'eqInt :: Word# -> Word# -> Bool
prim'ultWord :: Word# -> Word# -> Bool
prim'unsafeCoerce :: a -> b
prim'seq :: a -> b -> b
prim'runIO :: IO a -> a
prim'arrayNew :: Int# -> a -> IO (MutableArray# s a)
prim'arrayLen :: MutableArray# s a -> Int#
prim'arrayGet :: MutableArray# s a -> Int# -> a
prim'arraySet :: MutableArray# s a -> Int# -> a -> IO ()
prim'bytesNew :: Int# -> IO (MutableByteArray# s)
prim'bytesLen :: MutableByteArray# s -> Int#
prim'bytesGet :: MutableByteArray# s -> Int# -> Int#
prim'bytesSet :: MutableByteArray# s -> Int# -> Int# -> IO ()
prim'bytesGetU32 :: MutableByteArray# s -> Int# -> Word32#
prim'bytesSetU32 :: MutableByteArray# s -> Int# -> Word32# -> IO ()
prim'bytesCopy :: MutableByteArray# s -> Int# -> MutableByteArray# s -> Int# -> Int# -> IO ()
prim'bytesFill :: MutableByteArray# s -> Int# -> Int# -> Int# -> IO ()

infixl 6 +#, -#
infixl 7 *#
infix 4 <#, <=#, ==#, >=#

{-# INLINE (+#) #-}
(+#) :: Int# -> Int# -> Int#
a +# b = prim'addInt a b

{-# INLINE (-#) #-}
(-#) :: Int# -> Int# -> Int#
a -# b = prim'subInt a b

{-# INLINE (*#) #-}
(*#) :: Int# -> Int# -> Int#
a *# b = prim'mulInt a b

{-# INLINE (<#) #-}
(<#) :: Int# -> Int# -> Int#
a <# b = if prim'ltInt a b then 1# else 0#

{-# INLINE (<=#) #-}
(<=#) :: Int# -> Int# -> Int#
a <=# b = if prim'leInt a b then 1# else 0#

{-# INLINE (==#) #-}
(==#) :: Int# -> Int# -> Int#
a ==# b = if prim'eqInt (int2Word# a) (int2Word# b) then 1# else 0#

{-# INLINE (>=#) #-}
(>=#) :: Int# -> Int# -> Int#
a >=# b = if prim'geInt a b then 1# else 0#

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

{-# INLINE ltWord# #-}
ltWord# :: Word# -> Word# -> Int#
ltWord# a b = if prim'ultWord a b then 1# else 0#

{-# INLINE isTrue# #-}
isTrue# :: Int# -> Bool
isTrue# i = if prim'eqInt (int2Word# i) 0## then False else True

{-# INLINE uncheckedShiftL# #-}
uncheckedShiftL# :: Word# -> Int# -> Word#
uncheckedShiftL# w n = prim'shiftLInt w n

{-# INLINE uncheckedShiftRL# #-}
uncheckedShiftRL# :: Word# -> Int# -> Word#
uncheckedShiftRL# w n = prim'lshrWord w n

{-# INLINE word2Int# #-}
word2Int# :: Word# -> Int#
word2Int# w = prim'unsafeCoerce w

{-# INLINE int2Word# #-}
int2Word# :: Int# -> Word#
int2Word# i = prim'unsafeCoerce i

{-# INLINE word8ToWord# #-}
word8ToWord# :: Word8# -> Word#
word8ToWord# w = w

{-# INLINE wordToWord8# #-}
wordToWord8# :: Word# -> Word8#
wordToWord8# w = prim'andInt w 0xff##

{-# INLINE wordToWord32# #-}
wordToWord32# :: Word# -> Word32#
wordToWord32# w = prim'andInt w 0xffffffff##

{-# INLINE word32ToWord# #-}
word32ToWord# :: Word32# -> Word#
word32ToWord# w = w

{-# INLINE realWorld# #-}
realWorld# :: State# s
realWorld# = prim'unsafeCoerce ()

emptyBytes# :: MutableByteArray# RealWorld
emptyBytes# = prim'runIO (prim'bytesNew 0#)

emptySlots# :: MutableArray# RealWorld Any
emptySlots# = prim'runIO (prim'arrayNew 0# (prim'unsafeCoerce ()))

nullAddr# :: Addr#
nullAddr# = Addr# emptyBytes# emptySlots# 0#

{-# INLINE plusAddr# #-}
plusAddr# :: Addr# -> Int# -> Addr#
plusAddr# (Addr# bs slots off) d = Addr# bs slots (off +# d)

#ifdef MIMOID_FFI

-- An address of C memory has an empty byte array, and its offset is the address (ADR 0184).
foreign import ccall unsafe "mimoid_ffi_address" addrToInt# :: Addr# -> Int#
foreign import ccall unsafe "mimoid_ffi_uncaught" ffiUncaught# :: IO ()
foreign import ccall unsafe "mimoid_ffi_load" ffiLoad# :: Addr# -> Int# -> IO Int#
foreign import ccall unsafe "mimoid_ffi_store" ffiStore# :: Addr# -> Int# -> Int# -> IO ()
foreign import ccall unsafe "mimoid_ffi_copy" ffiCopy# :: Addr# -> Addr# -> Int# -> IO ()

rawAddr# :: Int# -> Addr#
rawAddr# a = Addr# emptyBytes# emptySlots# a

minusAddr# :: Addr# -> Addr# -> Int#
minusAddr# a b = addrToInt# a -# addrToInt# b
#else
{-# INLINE minusAddr# #-}
minusAddr# :: Addr# -> Addr# -> Int#
minusAddr# (Addr# _ _ off1) (Addr# _ _ off2) = off1 -# off2
#endif

#ifdef MIMOID_FFI
readIntOffAddr# :: Addr# -> Int# -> State# s -> (# State# s, Int# #)
readIntOffAddr# a idx s =
  let !v = prim'runIO (ffiLoad# (plusAddr# a (idx *# 8#)) 8#)
   in (# s, v #)

writeIntOffAddr# :: Addr# -> Int# -> Int# -> State# s -> State# s
writeIntOffAddr# a idx val s =
  prim'seq (prim'runIO (ffiStore# (plusAddr# a (idx *# 8#)) 8# val)) s

-- The bytes hold the C address, and the slot next to them keeps a byte array alive. C may
-- have written another address since, and then the slot is out of date.
readAddrOffAddr# :: Addr# -> Int# -> State# s -> (# State# s, Addr# #)
readAddrOffAddr# a idx s =
  let !(Addr# bs slots off) = plusAddr# a (idx *# 8#)
      !n = prim'runIO (ffiLoad# (Addr# bs slots off) 8#)
      slotIdx = word2Int# (prim'lshrWord (int2Word# off) 3#)
   in if prim'ltInt slotIdx (prim'arrayLen slots)
        then
          let !kept = slotAddr (prim'arrayGet slots slotIdx)
           in if prim'eqInt (int2Word# (addrToInt# kept)) (int2Word# n)
                then (# s, kept #)
                else (# s, rawAddr# n #)
        else (# s, rawAddr# n #)

slotAddr :: Any -> Addr#
slotAddr x = prim'unsafeCoerce x

writeAddrOffAddr# :: Addr# -> Int# -> Addr# -> State# s -> State# s
writeAddrOffAddr# a idx x s =
  let !(Addr# bs slots off) = plusAddr# a (idx *# 8#)
      slotIdx = word2Int# (prim'lshrWord (int2Word# off) 3#)
      stored = prim'runIO (ffiStore# (Addr# bs slots off) 8# (addrToInt# x))
   in if prim'ltInt slotIdx (prim'arrayLen slots)
        then prim'seq stored (prim'seq (prim'runIO (prim'arraySet slots slotIdx (prim'unsafeCoerce x))) s)
        else prim'seq stored s

readWord8OffAddr# :: Addr# -> Int# -> State# s -> (# State# s, Word8# #)
readWord8OffAddr# a idx s =
  let !v = prim'runIO (ffiLoad# (plusAddr# a idx) 1#)
   in (# s, int2Word# v #)

writeWord8OffAddr# :: Addr# -> Int# -> Word8# -> State# s -> State# s
writeWord8OffAddr# a idx w8 s =
  prim'seq (prim'runIO (ffiStore# (plusAddr# a idx) 1# (word2Int# w8))) s

copyAddrToAddrNonOverlapping# :: Addr# -> Addr# -> Int# -> State# s -> State# s
copyAddrToAddrNonOverlapping# src dst len s = prim'seq (prim'runIO (ffiCopy# dst src len)) s

copyByteArrayToAddr# :: ByteArray# -> Int# -> Addr# -> Int# -> State# s -> State# s
copyByteArrayToAddr# ba soff dst len s =
  if prim'eqInt (int2Word# len) 0##
    then s
    else prim'seq (prim'runIO (ffiCopy# dst (Addr# (prim'unsafeCoerce ba) emptySlots# soff) len)) s
#else
{-# INLINE readIntOffAddr# #-}
readIntOffAddr# :: Addr# -> Int# -> State# s -> (# State# s, Int# #)
readIntOffAddr# (Addr# bs _ off) idx s =
  let byteOff = off +# (idx *# 8#)
      u0 = word2Int# (prim'lshrWord (int2Word# byteOff) 2#)
      u1 = word2Int# (prim'lshrWord (int2Word# (byteOff +# 4#)) 2#)
      lo = word32ToWord# (prim'bytesGetU32 bs u0)
      hi = word32ToWord# (prim'bytesGetU32 bs u1)
      val = word2Int# (lo `or#` (hi `uncheckedShiftL#` 32#))
   in (# s, val #)

{-# INLINE writeIntOffAddr# #-}
writeIntOffAddr# :: Addr# -> Int# -> Int# -> State# s -> State# s
writeIntOffAddr# (Addr# bs _ off) idx val s =
  let byteOff = off +# (idx *# 8#)
      w = int2Word# val
      lo = wordToWord32# w
      hi = wordToWord32# (uncheckedShiftRL# w 32#)
      u0 = word2Int# (prim'lshrWord (int2Word# byteOff) 2#)
      u1 = word2Int# (prim'lshrWord (int2Word# (byteOff +# 4#)) 2#)
   in prim'seq (prim'runIO (prim'bytesSetU32 bs u0 lo))
        (prim'seq (prim'runIO (prim'bytesSetU32 bs u1 hi)) s)

{-# INLINE readAddrOffAddr# #-}
readAddrOffAddr# :: Addr# -> Int# -> State# s -> (# State# s, Addr# #)
readAddrOffAddr# (Addr# _ slots off) idx s =
  let slotIdx = word2Int# (prim'lshrWord (int2Word# off) 3#) +# idx
   in (# s, prim'unsafeCoerce (prim'arrayGet slots slotIdx) #)

{-# INLINE writeAddrOffAddr# #-}
writeAddrOffAddr# :: Addr# -> Int# -> Addr# -> State# s -> State# s
writeAddrOffAddr# (Addr# _ slots off) idx a s =
  let slotIdx = word2Int# (prim'lshrWord (int2Word# off) 3#) +# idx
   in prim'seq (prim'runIO (prim'arraySet slots slotIdx (prim'unsafeCoerce a))) s

{-# INLINE readWord8OffAddr# #-}
readWord8OffAddr# :: Addr# -> Int# -> State# s -> (# State# s, Word8# #)
readWord8OffAddr# (Addr# bs _ off) idx s =
  (# s, int2Word# (prim'bytesGet bs (off +# idx)) #)

{-# INLINE writeWord8OffAddr# #-}
writeWord8OffAddr# :: Addr# -> Int# -> Word8# -> State# s -> State# s
writeWord8OffAddr# (Addr# bs _ off) idx w8 s =
  prim'seq (prim'runIO (prim'bytesSet bs (off +# idx) (word2Int# w8))) s

{-# INLINE copyAddrToAddrNonOverlapping# #-}
copyAddrToAddrNonOverlapping# :: Addr# -> Addr# -> Int# -> State# s -> State# s
copyAddrToAddrNonOverlapping# (Addr# src _ soff) (Addr# dst _ doff) len s =
  prim'seq (prim'runIO (prim'bytesCopy dst doff src soff len)) s

{-# INLINE copyByteArrayToAddr# #-}
copyByteArrayToAddr# :: ByteArray# -> Int# -> Addr# -> Int# -> State# s -> State# s
copyByteArrayToAddr# ba soff (Addr# dst _ doff) len s =
  prim'seq (prim'runIO (prim'bytesCopy dst doff (prim'unsafeCoerce ba) soff len)) s

#endif

{-# INLINE indexWord8Array# #-}
indexWord8Array# :: ByteArray# -> Int# -> Word8#
indexWord8Array# ba i = int2Word# (prim'bytesGet (prim'unsafeCoerce ba) i)

{-# INLINE sizeofByteArray# #-}
sizeofByteArray# :: ByteArray# -> Int#
sizeofByteArray# ba = prim'bytesLen (prim'unsafeCoerce ba)

{-# INLINE keepAlive# #-}
keepAlive# :: o -> State# s -> (State# s -> r) -> r
keepAlive# x s f = prim'seq x (f s)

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
  fromList xs = prim'unsafeCoerce xs
  toList xs = prim'unsafeCoerce xs

build :: (forall b. (a -> b -> b) -> b -> b) -> [a]
build g = g (:) []

augment :: (forall b. (a -> b -> b) -> b -> b) -> [a] -> [a]
augment g xs = g (:) xs

{-# INLINE inline #-}
inline :: a -> a
inline x = x
