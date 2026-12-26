{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
{-# LANGUAGE CPP #-}
-- GHC.Exts (ADR 0049, ADR 0069, ADR 0120, ADR 0132, ADR 0204, ADR 0205).
module GHC.Exts
  ( Any
  , IsString (..)
  , Int (..)
  , Word (..)
  , Char (..)
  , Double (..)
  , Float (..)
  , Int#
  , Word#
  , Char#
  , Double#
  , Float#
  , Int8#
  , Int16#
  , Int32#
  , Int64#
  , Word8#
  , Word16#
  , Word32#
  , Word64#
  , State#
  , RealWorld
  , Addr# (..)
  , Ptr (..)
  , ByteArray#
  , Array#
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
  , withinBytes#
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
  , sizeofByteArray#
  , newArray#
  , readArray#
  , writeArray#
  , sizeofMutableArray#
  , copyMutableArray#
  , sameMutableArray#
  , indexArray#
  , sizeofArray#
  , unsafeFreezeArray#
  , unsafeThawArray#
  , copyArray#
  , cloneArray#
  , freezeArray#
  , thawArray#
  , newSmallArray#
  , readSmallArray#
  , writeSmallArray#
  , newByteArray#
  , setByteArray#
  , copyMutableByteArray#
  , indexCharArray#
  , readCharArray#
  , writeCharArray#
  , indexWideCharArray#
  , readWideCharArray#
  , writeWideCharArray#
  , indexIntArray#
  , readIntArray#
  , writeIntArray#
  , indexWordArray#
  , readWordArray#
  , writeWordArray#
  , indexFloatArray#
  , readFloatArray#
  , writeFloatArray#
  , indexDoubleArray#
  , readDoubleArray#
  , writeDoubleArray#
  , indexInt8Array#
  , readInt8Array#
  , writeInt8Array#
  , indexInt16Array#
  , readInt16Array#
  , writeInt16Array#
  , indexInt32Array#
  , readInt32Array#
  , writeInt32Array#
  , indexInt64Array#
  , readInt64Array#
  , writeInt64Array#
  , indexWord8Array#
  , readWord8Array#
  , writeWord8Array#
  , indexWord16Array#
  , readWord16Array#
  , writeWord16Array#
  , indexWord32Array#
  , readWord32Array#
  , writeWord32Array#
  , indexWord64Array#
  , readWord64Array#
  , writeWord64Array#
  , unsafeFreezeByteArray#
  , unsafeThawByteArray#
  , sizeofMutableByteArray#
  , getSizeofMutableByteArray#
  , sameMutableByteArray#
  , copyByteArray#
  , keepAlive#
  , unsafeCoerce#
  , tagToEnum#
  , dataToTag#
  , (>#)
  , (/=#)
  , negateInt#
  , quotInt#
  , remInt#
  , quotRemInt#
  , uncheckedIShiftL#
  , uncheckedIShiftRA#
  , uncheckedIShiftRL#
  , plusWord#
  , minusWord#
  , timesWord#
  , quotWord#
  , remWord#
  , xor#
  , neWord#
  , gtWord#
  , geWord#
  , leWord#
  , ord#
  , chr#
  , eqChar#
  , neChar#
  , narrow8Int#
  , narrow16Int#
  , narrow32Int#
  , narrow8Word#
  , narrow16Word#
  , narrow32Word#
  , int8ToInt#
  , intToInt8#
  , int16ToInt#
  , intToInt16#
  , int32ToInt#
  , intToInt32#
  , int64ToInt#
  , intToInt64#
  , word16ToWord#
  , wordToWord16#
  , word64ToWord#
  , wordToWord64#
  , word16ToInt16#
  , int16ToWord16#
  , word32ToInt32#
  , int32ToWord32#
  , indexCharOffAddr#
  , indexWideCharOffAddr#
  , indexInt8OffAddr#
  , indexInt16OffAddr#
  , indexInt32OffAddr#
  , indexInt64OffAddr#
  , indexIntOffAddr#
  , indexWord8OffAddr#
  , indexWord16OffAddr#
  , indexWord32OffAddr#
  , indexWord64OffAddr#
  , indexWordOffAddr#
  , byteSwap16#
  , byteSwap32#
  , byteSwap64#
  , byteSwap#
  , prim'latin1Bytes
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

import GHC.Internal.FloatBits (castDoubleToWord64, castFloatToWord32, castWord32ToFloat, castWord64ToDouble)
import GHC.IsList (IsList (..))
import Data.Coerce (coerce)
import Data.Ord (Down (..))
import Data.Kind (Constraint)
import GHC.Prim (RealWorld, State#)
import Data.String (IsString (..))

data Any
data Int#
data Word#
data Char#
data Double#
data Float#
-- GHC makes these types of their own.
type Int8# = Int#
type Int16# = Int#
type Int32# = Int#
type Int64# = Int#
type Word8# = Word#
type Word16# = Word#
type Word32# = Word#
type Word64# = Word#
data ByteArray#
data MutableArray# s a
type Array# = MutableArray# RealWorld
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
prim'gtInt, prim'neInt :: Int# -> Int# -> Bool
prim'negInt :: Int# -> Int#
-- These do not check the divisor.
prim'rawQuotInt, prim'rawRemInt :: Int# -> Int# -> Int#
prim'rawQuotWord, prim'rawRemWord :: Word# -> Word# -> Word#
prim'addWord, prim'subWord, prim'mulWord :: Word# -> Word# -> Word#
prim'neWord, prim'gtWord, prim'geWord, prim'leWord :: Word# -> Word# -> Bool
prim'narrowInt8, prim'narrowInt16, prim'narrowInt32 :: Int# -> Int#
prim'ord :: Char# -> Int#
prim'chr :: Int# -> Char#
prim'eqChar, prim'neChar :: Char# -> Char# -> Bool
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
prim'arrayCopyOne :: MutableArray# s a -> Int# -> MutableArray# s a -> Int# -> ()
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
infix 4 <#, <=#, ==#, >=#, >#, /=#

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

-- Runs an action that uses the `n` bytes at an address. The action stops the program instead
-- if a byte array of Haskell does not hold all of them. Nothing says how long C memory is.
withinBytes# :: Addr# -> Int# -> IO a -> IO a
withinBytes# a n act = if holdsBytes# a n then act else arrayRangeError "an index"

holdsBytes# :: Addr# -> Int# -> Bool
holdsBytes# (Addr# bs _ off) n =
  let !size = prim'bytesLen bs
   in if prim'eqInt (int2Word# size) 0## then True else spanInside size off n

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
  let !p = plusAddr# a (idx *# 8#)
      !v = prim'runIO (withinBytes# p 8# (ffiLoad# p 8#))
   in (# s, v #)

writeIntOffAddr# :: Addr# -> Int# -> Int# -> State# s -> State# s
writeIntOffAddr# a idx val s =
  let !p = plusAddr# a (idx *# 8#)
   in prim'seq (prim'runIO (withinBytes# p 8# (ffiStore# p 8# val))) s

-- The bytes hold the C address, and the slot next to them keeps a byte array alive. C may
-- have written another address since, and then the slot is out of date.
readAddrOffAddr# :: Addr# -> Int# -> State# s -> (# State# s, Addr# #)
readAddrOffAddr# a idx s =
  let !(Addr# bs slots off) = plusAddr# a (idx *# 8#)
      !p = Addr# bs slots off
      !n = prim'runIO (withinBytes# p 8# (ffiLoad# p 8#))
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
      !p = Addr# bs slots off
      stored = prim'runIO (withinBytes# p 8# (ffiStore# p 8# (addrToInt# x)))
   in if prim'ltInt slotIdx (prim'arrayLen slots)
        then prim'seq stored (prim'seq (prim'runIO (prim'arraySet slots slotIdx (prim'unsafeCoerce x))) s)
        else prim'seq stored s

readWord8OffAddr# :: Addr# -> Int# -> State# s -> (# State# s, Word8# #)
readWord8OffAddr# a idx s =
  let !p = plusAddr# a idx
      !v = prim'runIO (withinBytes# p 1# (ffiLoad# p 1#))
   in (# s, int2Word# v #)

writeWord8OffAddr# :: Addr# -> Int# -> Word8# -> State# s -> State# s
writeWord8OffAddr# a idx w8 s =
  let !p = plusAddr# a idx
   in prim'seq (prim'runIO (withinBytes# p 1# (ffiStore# p 1# (word2Int# w8)))) s

copyAddrToAddrNonOverlapping# :: Addr# -> Addr# -> Int# -> State# s -> State# s
copyAddrToAddrNonOverlapping# src dst len s =
  if prim'eqInt (int2Word# len) 0##
    then s
    else
      if prim'ltInt 0# len && holdsBytes# src len && holdsBytes# dst len
        then prim'seq (prim'runIO (ffiCopy# dst src len)) s
        else arrayRangeError "a copy"

copyByteArrayToAddr# :: ByteArray# -> Int# -> Addr# -> Int# -> State# s -> State# s
copyByteArrayToAddr# ba soff dst len s =
  if prim'eqInt (int2Word# len) 0##
    then s
    else
      if spanInside (prim'bytesLen (prim'unsafeCoerce ba)) soff len && holdsBytes# dst len
        then prim'seq (prim'runIO (ffiCopy# dst (Addr# (prim'unsafeCoerce ba) emptySlots# soff) len)) s
        else arrayRangeError "a copy"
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

-- Only the slots hold the addresses, and a slot that the array does not have stops the
-- program: what a read outside gives is not an address.
{-# INLINE readAddrOffAddr# #-}
readAddrOffAddr# :: Addr# -> Int# -> State# s -> (# State# s, Addr# #)
readAddrOffAddr# (Addr# _ slots off) idx s =
  let slotIdx = word2Int# (prim'lshrWord (int2Word# off) 3#) +# idx
   in if spanInArray slots slotIdx 1#
        then (# s, prim'unsafeCoerce (prim'arrayGet slots slotIdx) #)
        else arrayRangeError "an index"

{-# INLINE writeAddrOffAddr# #-}
writeAddrOffAddr# :: Addr# -> Int# -> Addr# -> State# s -> State# s
writeAddrOffAddr# (Addr# _ slots off) idx a s =
  let slotIdx = word2Int# (prim'lshrWord (int2Word# off) 3#) +# idx
   in if spanInArray slots slotIdx 1#
        then prim'seq (prim'runIO (prim'arraySet slots slotIdx (prim'unsafeCoerce a))) s
        else arrayRangeError "an index"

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

-- The operations of ADR 0204 -------------------------------------------------

-- The lowering replaces the uses of these two, because they need the type at the use.
tagToEnum# :: Int# -> a
tagToEnum# i = prim'unsafeCoerce i

dataToTag# :: a -> Int#
dataToTag# x = prim'unsafeCoerce x

-- The byte at an offset, and little-endian words that start at an offset. The byte array of
-- an address checks the offset, and an address of C memory has an empty one.
load8# :: Addr# -> Int# -> Word#
#ifdef MIMOID_FFI
load8# (Addr# bs slots off) i =
  if prim'eqInt (int2Word# (prim'bytesLen bs)) 0##
    then int2Word# (prim'runIO (ffiLoad# (Addr# bs slots (off +# i)) 1#))
    else int2Word# (prim'bytesGet bs (off +# i))
#else
load8# (Addr# bs _ off) i = int2Word# (prim'bytesGet bs (off +# i))
#endif

load16#, load32#, load64# :: Addr# -> Int# -> Word#
load16# a i = load8# a i `or#` (load8# a (i +# 1#) `uncheckedShiftL#` 8#)
load32# a i = load16# a i `or#` (load16# a (i +# 2#) `uncheckedShiftL#` 16#)
load64# a i = load32# a i `or#` (load32# a (i +# 4#) `uncheckedShiftL#` 32#)

-- The bytes of a primitive string literal. The string holds each byte as a character in
-- UTF-8, and `n` is the number of bytes.
prim'latin1Bytes :: MutableByteArray# RealWorld -> Int# -> MutableByteArray# RealWorld
prim'latin1Bytes src n =
  let !dst = prim'runIO (prim'bytesNew n)
   in latin1Go src n dst 0# 0#

latin1Go :: MutableByteArray# RealWorld -> Int# -> MutableByteArray# RealWorld -> Int# -> Int# -> MutableByteArray# RealWorld
latin1Go src n dst i j =
  if prim'geInt j n
    then dst
    else
      let !b = prim'bytesGet src i
       in if prim'ltInt b 128#
            then
              let !_ = prim'runIO (prim'bytesSet dst j b)
               in latin1Go src n dst (i +# 1#) (j +# 1#)
            else
              let !high = (int2Word# b `and#` 3##) `uncheckedShiftL#` 6#
                  !low = int2Word# (prim'bytesGet src (i +# 1#)) `and#` 63##
                  !_ = prim'runIO (prim'bytesSet dst j (word2Int# (high `or#` low)))
               in latin1Go src n dst (i +# 2#) (j +# 1#)

{-# INLINE (>#) #-}
(>#) :: Int# -> Int# -> Int#
a ># b = if prim'gtInt a b then 1# else 0#

{-# INLINE (/=#) #-}
(/=#) :: Int# -> Int# -> Int#
a /=# b = if prim'neInt a b then 1# else 0#

{-# INLINE negateInt# #-}
negateInt# :: Int# -> Int#
negateInt# a = prim'negInt a

{-# INLINE quotInt# #-}
quotInt# :: Int# -> Int# -> Int#
quotInt# a b = prim'rawQuotInt a b

{-# INLINE remInt# #-}
remInt# :: Int# -> Int# -> Int#
remInt# a b = prim'rawRemInt a b

{-# INLINE quotRemInt# #-}
quotRemInt# :: Int# -> Int# -> (# Int#, Int# #)
quotRemInt# a b = (# prim'rawQuotInt a b, prim'rawRemInt a b #)

{-# INLINE uncheckedIShiftL# #-}
uncheckedIShiftL# :: Int# -> Int# -> Int#
uncheckedIShiftL# i n = word2Int# (prim'shiftLInt (int2Word# i) n)

{-# INLINE uncheckedIShiftRA# #-}
uncheckedIShiftRA# :: Int# -> Int# -> Int#
uncheckedIShiftRA# i n = word2Int# (prim'shiftRInt (int2Word# i) n)

{-# INLINE uncheckedIShiftRL# #-}
uncheckedIShiftRL# :: Int# -> Int# -> Int#
uncheckedIShiftRL# i n = word2Int# (prim'lshrWord (int2Word# i) n)

{-# INLINE plusWord# #-}
plusWord# :: Word# -> Word# -> Word#
plusWord# a b = prim'addWord a b

{-# INLINE minusWord# #-}
minusWord# :: Word# -> Word# -> Word#
minusWord# a b = prim'subWord a b

{-# INLINE timesWord# #-}
timesWord# :: Word# -> Word# -> Word#
timesWord# a b = prim'mulWord a b

{-# INLINE quotWord# #-}
quotWord# :: Word# -> Word# -> Word#
quotWord# a b = prim'rawQuotWord a b

{-# INLINE remWord# #-}
remWord# :: Word# -> Word# -> Word#
remWord# a b = prim'rawRemWord a b

{-# INLINE xor# #-}
xor# :: Word# -> Word# -> Word#
xor# a b = prim'xorInt a b

{-# INLINE neWord# #-}
neWord# :: Word# -> Word# -> Int#
neWord# a b = if prim'neWord a b then 1# else 0#

{-# INLINE gtWord# #-}
gtWord# :: Word# -> Word# -> Int#
gtWord# a b = if prim'gtWord a b then 1# else 0#

{-# INLINE geWord# #-}
geWord# :: Word# -> Word# -> Int#
geWord# a b = if prim'geWord a b then 1# else 0#

{-# INLINE leWord# #-}
leWord# :: Word# -> Word# -> Int#
leWord# a b = if prim'leWord a b then 1# else 0#

{-# INLINE ord# #-}
ord# :: Char# -> Int#
ord# c = prim'ord c

{-# INLINE chr# #-}
chr# :: Int# -> Char#
chr# i = prim'chr i

{-# INLINE eqChar# #-}
eqChar# :: Char# -> Char# -> Int#
eqChar# a b = if prim'eqChar a b then 1# else 0#

{-# INLINE neChar# #-}
neChar# :: Char# -> Char# -> Int#
neChar# a b = if prim'neChar a b then 1# else 0#

{-# INLINE narrow8Int# #-}
narrow8Int# :: Int# -> Int#
narrow8Int# i = prim'narrowInt8 i

{-# INLINE narrow16Int# #-}
narrow16Int# :: Int# -> Int#
narrow16Int# i = prim'narrowInt16 i

{-# INLINE narrow32Int# #-}
narrow32Int# :: Int# -> Int#
narrow32Int# i = prim'narrowInt32 i

{-# INLINE narrow8Word# #-}
narrow8Word# :: Word# -> Word#
narrow8Word# w = prim'andInt w 0xff##

{-# INLINE narrow16Word# #-}
narrow16Word# :: Word# -> Word#
narrow16Word# w = prim'andInt w 0xffff##

{-# INLINE narrow32Word# #-}
narrow32Word# :: Word# -> Word#
narrow32Word# w = prim'andInt w 0xffffffff##

{-# INLINE int8ToInt# #-}
int8ToInt# :: Int8# -> Int#
int8ToInt# i = i

{-# INLINE intToInt8# #-}
intToInt8# :: Int# -> Int8#
intToInt8# i = narrow8Int# i

{-# INLINE int16ToInt# #-}
int16ToInt# :: Int16# -> Int#
int16ToInt# i = i

{-# INLINE intToInt16# #-}
intToInt16# :: Int# -> Int16#
intToInt16# i = narrow16Int# i

{-# INLINE int32ToInt# #-}
int32ToInt# :: Int32# -> Int#
int32ToInt# i = i

{-# INLINE intToInt32# #-}
intToInt32# :: Int# -> Int32#
intToInt32# i = narrow32Int# i

{-# INLINE int64ToInt# #-}
int64ToInt# :: Int64# -> Int#
int64ToInt# i = i

{-# INLINE intToInt64# #-}
intToInt64# :: Int# -> Int64#
intToInt64# i = i

{-# INLINE word16ToWord# #-}
word16ToWord# :: Word16# -> Word#
word16ToWord# w = w

{-# INLINE wordToWord16# #-}
wordToWord16# :: Word# -> Word16#
wordToWord16# w = narrow16Word# w

{-# INLINE word64ToWord# #-}
word64ToWord# :: Word64# -> Word#
word64ToWord# w = w

{-# INLINE wordToWord64# #-}
wordToWord64# :: Word# -> Word64#
wordToWord64# w = w

{-# INLINE word16ToInt16# #-}
word16ToInt16# :: Word16# -> Int16#
word16ToInt16# w = narrow16Int# (word2Int# w)

{-# INLINE int16ToWord16# #-}
int16ToWord16# :: Int16# -> Word16#
int16ToWord16# i = narrow16Word# (int2Word# i)

{-# INLINE word32ToInt32# #-}
word32ToInt32# :: Word32# -> Int32#
word32ToInt32# w = narrow32Int# (word2Int# w)

{-# INLINE int32ToWord32# #-}
int32ToWord32# :: Int32# -> Word32#
int32ToWord32# i = narrow32Word# (int2Word# i)

{-# INLINE indexCharOffAddr# #-}
indexCharOffAddr# :: Addr# -> Int# -> Char#
indexCharOffAddr# a i = prim'chr (word2Int# (load8# a i))

{-# INLINE indexWideCharOffAddr# #-}
indexWideCharOffAddr# :: Addr# -> Int# -> Char#
indexWideCharOffAddr# a i = prim'chr (word2Int# (load32# a (i *# 4#)))

{-# INLINE indexInt8OffAddr# #-}
indexInt8OffAddr# :: Addr# -> Int# -> Int8#
indexInt8OffAddr# a i = narrow8Int# (word2Int# (load8# a i))

{-# INLINE indexInt16OffAddr# #-}
indexInt16OffAddr# :: Addr# -> Int# -> Int16#
indexInt16OffAddr# a i = narrow16Int# (word2Int# (load16# a (i *# 2#)))

{-# INLINE indexInt32OffAddr# #-}
indexInt32OffAddr# :: Addr# -> Int# -> Int32#
indexInt32OffAddr# a i = narrow32Int# (word2Int# (load32# a (i *# 4#)))

{-# INLINE indexInt64OffAddr# #-}
indexInt64OffAddr# :: Addr# -> Int# -> Int64#
indexInt64OffAddr# a i = word2Int# (load64# a (i *# 8#))

{-# INLINE indexIntOffAddr# #-}
indexIntOffAddr# :: Addr# -> Int# -> Int#
indexIntOffAddr# a i = indexInt64OffAddr# a i

{-# INLINE indexWord8OffAddr# #-}
indexWord8OffAddr# :: Addr# -> Int# -> Word8#
indexWord8OffAddr# a i = load8# a i

{-# INLINE indexWord16OffAddr# #-}
indexWord16OffAddr# :: Addr# -> Int# -> Word16#
indexWord16OffAddr# a i = load16# a (i *# 2#)

{-# INLINE indexWord32OffAddr# #-}
indexWord32OffAddr# :: Addr# -> Int# -> Word32#
indexWord32OffAddr# a i = load32# a (i *# 4#)

{-# INLINE indexWord64OffAddr# #-}
indexWord64OffAddr# :: Addr# -> Int# -> Word64#
indexWord64OffAddr# a i = load64# a (i *# 8#)

{-# INLINE indexWordOffAddr# #-}
indexWordOffAddr# :: Addr# -> Int# -> Word#
indexWordOffAddr# a i = indexWord64OffAddr# a i

{-# INLINE byteSwap16# #-}
byteSwap16# :: Word# -> Word#
byteSwap16# w = ((w `uncheckedShiftRL#` 8#) `and#` 0xff##) `or#` ((w `and#` 0xff##) `uncheckedShiftL#` 8#)

{-# INLINE byteSwap32# #-}
byteSwap32# :: Word# -> Word#
byteSwap32# w = byteSwap16# (w `uncheckedShiftRL#` 16#) `or#` (byteSwap16# w `uncheckedShiftL#` 16#)

{-# INLINE byteSwap64# #-}
byteSwap64# :: Word64# -> Word64#
byteSwap64# w = byteSwap32# (w `uncheckedShiftRL#` 32#) `or#` (byteSwap32# w `uncheckedShiftL#` 32#)

{-# INLINE byteSwap# #-}
byteSwap# :: Word# -> Word#
byteSwap# w = byteSwap64# w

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
copyMutableArray# src soff dst doff len s =
  if spanInArray src soff len && spanInArray dst doff len
    then
      -- The arrays can be the same one, so the copy starts at the end that it does not overwrite.
      if prim'ltInt soff doff then down (len -# 1#) s else up 0# s
    else arrayRangeError "a copy"
  where
    up i st = if prim'ltInt i len then prim'seq (one i) (up (i +# 1#) st) else st
    down i st = if prim'ltInt i 0# then st else prim'seq (one i) (down (i -# 1#) st)
    one i = prim'arrayCopyOne dst (doff +# i) src (soff +# i)

-- Whether the `len` elements from `off` are all in the array.
spanInArray :: MutableArray# s a -> Int# -> Int# -> Bool
spanInArray arr off len = spanInside (prim'arrayLen arr) off len

-- The same for an array of `size` elements.
spanInside :: Int# -> Int# -> Int# -> Bool
spanInside size off len =
  if prim'ltInt len 0# then False else if prim'ltInt off 0# then False else prim'leInt off (size -# len)

{-# NOINLINE arrayRangeError #-}
arrayRangeError :: String -> a
arrayRangeError what = error ("GHC.Exts: " ++ what ++ " outside the array")

{-# INLINE sameMutableArray# #-}
sameMutableArray# :: MutableArray# s a -> MutableArray# s a -> Int#
sameMutableArray# a b = if prim'eqInt (prim'unsafeCoerce a) (prim'unsafeCoerce b) then 1# else 0#

{-# INLINE indexArray# #-}
indexArray# :: Array# a -> Int# -> (# a #)
indexArray# arr i =
  if prim'ultWord (int2Word# i) (int2Word# (prim'arrayLen arr))
    then (# prim'arrayGet arr i #)
    else arrayRangeError "an index"

{-# INLINE sizeofArray# #-}
sizeofArray# :: Array# a -> Int#
sizeofArray# = prim'arrayLen

-- An Array# is the MutableArray# itself, so neither direction copies.
{-# INLINE unsafeFreezeArray# #-}
unsafeFreezeArray# :: MutableArray# s a -> State# s -> (# State# s, Array# a #)
unsafeFreezeArray# arr s = (# s, prim'unsafeCoerce arr #)

{-# INLINE unsafeThawArray# #-}
unsafeThawArray# :: Array# a -> State# s -> (# State# s, MutableArray# s a #)
unsafeThawArray# arr s = (# s, prim'unsafeCoerce arr #)

{-# INLINE copyArray# #-}
copyArray# :: Array# a -> Int# -> MutableArray# s a -> Int# -> Int# -> State# s -> State# s
copyArray# src = copyMutableArray# (prim'unsafeCoerce src)

cloneArray# :: Array# a -> Int# -> Int# -> Array# a
cloneArray# src off len =
  case thawArray# src off len realWorld# of
    (# _, arr #) -> arr

{-# INLINE freezeArray# #-}
freezeArray# :: MutableArray# s a -> Int# -> Int# -> State# s -> (# State# s, Array# a #)
freezeArray# src off len s =
  case thawArray# (prim'unsafeCoerce src) off len s of
    (# s1, arr #) -> (# s1, prim'unsafeCoerce arr #)

thawArray# :: Array# a -> Int# -> Int# -> State# s -> (# State# s, MutableArray# s a #)
thawArray# src off len s =
  if spanInArray src off len
    then case newArray# len (prim'unsafeCoerce ()) s of
      (# s1, dst #) -> case copyArray# src off dst 0# len s1 of
        s2 -> (# s2, dst #)
    else arrayRangeError "a copy"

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

-- The elements of a byte array are little-endian (ADR 0205). An index outside the array stops
-- the program; GHC does not say what happens there. The index counts elements.
{-# INLINE elementIn# #-}
elementIn# :: MutableByteArray# s -> Int# -> Int# -> Bool
elementIn# ba i scale = prim'ultWord (int2Word# i) (prim'lshrWord (int2Word# (prim'bytesLen ba)) scale)

getElem8#, getElem16#, getElem32#, getElem64# :: MutableByteArray# s -> Int# -> Word#
getElem8# ba i = if elementIn# ba i 0# then byteAt# ba i else arrayRangeError "an index"
getElem16# ba i =
  if elementIn# ba i 1#
    then case i *# 2# of j -> byteAt# ba j `or#` (byteAt# ba (j +# 1#) `uncheckedShiftL#` 8#)
    else arrayRangeError "an index"
getElem32# ba i = if elementIn# ba i 2# then prim'bytesGetU32 ba i else arrayRangeError "an index"
getElem64# ba i =
  if elementIn# ba i 3#
    then case i *# 2# of j -> prim'bytesGetU32 ba j `or#` (prim'bytesGetU32 ba (j +# 1#) `uncheckedShiftL#` 32#)
    else arrayRangeError "an index"

{-# INLINE byteAt# #-}
byteAt# :: MutableByteArray# s -> Int# -> Word#
byteAt# ba i = int2Word# (prim'bytesGet ba i)

setElem8#, setElem16#, setElem32#, setElem64# :: MutableByteArray# s -> Int# -> Word# -> State# s -> State# s
setElem8# ba i w s = if elementIn# ba i 0# then setByteAt# ba i w s else arrayRangeError "an index"
setElem16# ba i w s =
  if elementIn# ba i 1#
    then case i *# 2# of j -> setByteAt# ba (j +# 1#) (w `uncheckedShiftRL#` 8#) (setByteAt# ba j w s)
    else arrayRangeError "an index"
setElem32# ba i w s =
  if elementIn# ba i 2#
    then prim'seq (prim'runIO (prim'bytesSetU32 ba i w)) s
    else arrayRangeError "an index"
setElem64# ba i w s =
  if elementIn# ba i 3#
    then case i *# 2# of
      j ->
        prim'seq
          (prim'runIO (prim'bytesSetU32 ba j (narrow32Word# w)))
          (prim'seq (prim'runIO (prim'bytesSetU32 ba (j +# 1#) (w `uncheckedShiftRL#` 32#))) s)
    else arrayRangeError "an index"

{-# INLINE setByteAt# #-}
setByteAt# :: MutableByteArray# s -> Int# -> Word# -> State# s -> State# s
setByteAt# ba i w s = prim'seq (prim'runIO (prim'bytesSet ba i (word2Int# (w `and#` 0xff##)))) s


{-# INLINE indexCharArray# #-}
indexCharArray# :: ByteArray# -> Int# -> Char#
indexCharArray# ba i = prim'chr (word2Int# (getElem8# (prim'unsafeCoerce ba) i))

{-# INLINE readCharArray# #-}
readCharArray# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Char# #)
readCharArray# ba i s = let !x = prim'chr (word2Int# (getElem8# ba i)) in (# s, x #)

{-# INLINE writeCharArray# #-}
writeCharArray# :: MutableByteArray# s -> Int# -> Char# -> State# s -> State# s
writeCharArray# ba i x s = setElem8# ba i (int2Word# (prim'ord x)) s

{-# INLINE indexWideCharArray# #-}
indexWideCharArray# :: ByteArray# -> Int# -> Char#
indexWideCharArray# ba i = prim'chr (word2Int# (getElem32# (prim'unsafeCoerce ba) i))

{-# INLINE readWideCharArray# #-}
readWideCharArray# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Char# #)
readWideCharArray# ba i s = let !x = prim'chr (word2Int# (getElem32# ba i)) in (# s, x #)

{-# INLINE writeWideCharArray# #-}
writeWideCharArray# :: MutableByteArray# s -> Int# -> Char# -> State# s -> State# s
writeWideCharArray# ba i x s = setElem32# ba i (int2Word# (prim'ord x)) s

{-# INLINE indexIntArray# #-}
indexIntArray# :: ByteArray# -> Int# -> Int#
indexIntArray# ba i = word2Int# (getElem64# (prim'unsafeCoerce ba) i)

{-# INLINE readIntArray# #-}
readIntArray# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Int# #)
readIntArray# ba i s = let !x = word2Int# (getElem64# ba i) in (# s, x #)

{-# INLINE writeIntArray# #-}
writeIntArray# :: MutableByteArray# s -> Int# -> Int# -> State# s -> State# s
writeIntArray# ba i x s = setElem64# ba i (int2Word# x) s

{-# INLINE indexWordArray# #-}
indexWordArray# :: ByteArray# -> Int# -> Word#
indexWordArray# ba i = getElem64# (prim'unsafeCoerce ba) i

{-# INLINE readWordArray# #-}
readWordArray# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Word# #)
readWordArray# ba i s = let !x = getElem64# ba i in (# s, x #)

{-# INLINE writeWordArray# #-}
writeWordArray# :: MutableByteArray# s -> Int# -> Word# -> State# s -> State# s
writeWordArray# ba i x s = setElem64# ba i x s

{-# INLINE indexFloatArray# #-}
indexFloatArray# :: ByteArray# -> Int# -> Float#
indexFloatArray# ba i = prim'unsafeCoerce (castWord32ToFloat (prim'unsafeCoerce (getElem32# (prim'unsafeCoerce ba) i)))

{-# INLINE readFloatArray# #-}
readFloatArray# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Float# #)
readFloatArray# ba i s = let !x = prim'unsafeCoerce (castWord32ToFloat (prim'unsafeCoerce (getElem32# ba i))) in (# s, x #)

{-# INLINE writeFloatArray# #-}
writeFloatArray# :: MutableByteArray# s -> Int# -> Float# -> State# s -> State# s
writeFloatArray# ba i x s = setElem32# ba i (prim'unsafeCoerce (castFloatToWord32 (prim'unsafeCoerce x))) s

{-# INLINE indexDoubleArray# #-}
indexDoubleArray# :: ByteArray# -> Int# -> Double#
indexDoubleArray# ba i = prim'unsafeCoerce (castWord64ToDouble (prim'unsafeCoerce (getElem64# (prim'unsafeCoerce ba) i)))

{-# INLINE readDoubleArray# #-}
readDoubleArray# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Double# #)
readDoubleArray# ba i s = let !x = prim'unsafeCoerce (castWord64ToDouble (prim'unsafeCoerce (getElem64# ba i))) in (# s, x #)

{-# INLINE writeDoubleArray# #-}
writeDoubleArray# :: MutableByteArray# s -> Int# -> Double# -> State# s -> State# s
writeDoubleArray# ba i x s = setElem64# ba i (prim'unsafeCoerce (castDoubleToWord64 (prim'unsafeCoerce x))) s

{-# INLINE indexInt8Array# #-}
indexInt8Array# :: ByteArray# -> Int# -> Int8#
indexInt8Array# ba i = narrow8Int# (word2Int# (getElem8# (prim'unsafeCoerce ba) i))

{-# INLINE readInt8Array# #-}
readInt8Array# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Int8# #)
readInt8Array# ba i s = let !x = narrow8Int# (word2Int# (getElem8# ba i)) in (# s, x #)

{-# INLINE writeInt8Array# #-}
writeInt8Array# :: MutableByteArray# s -> Int# -> Int8# -> State# s -> State# s
writeInt8Array# ba i x s = setElem8# ba i (int2Word# x) s

{-# INLINE indexInt16Array# #-}
indexInt16Array# :: ByteArray# -> Int# -> Int16#
indexInt16Array# ba i = narrow16Int# (word2Int# (getElem16# (prim'unsafeCoerce ba) i))

{-# INLINE readInt16Array# #-}
readInt16Array# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Int16# #)
readInt16Array# ba i s = let !x = narrow16Int# (word2Int# (getElem16# ba i)) in (# s, x #)

{-# INLINE writeInt16Array# #-}
writeInt16Array# :: MutableByteArray# s -> Int# -> Int16# -> State# s -> State# s
writeInt16Array# ba i x s = setElem16# ba i (int2Word# x) s

{-# INLINE indexInt32Array# #-}
indexInt32Array# :: ByteArray# -> Int# -> Int32#
indexInt32Array# ba i = narrow32Int# (word2Int# (getElem32# (prim'unsafeCoerce ba) i))

{-# INLINE readInt32Array# #-}
readInt32Array# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Int32# #)
readInt32Array# ba i s = let !x = narrow32Int# (word2Int# (getElem32# ba i)) in (# s, x #)

{-# INLINE writeInt32Array# #-}
writeInt32Array# :: MutableByteArray# s -> Int# -> Int32# -> State# s -> State# s
writeInt32Array# ba i x s = setElem32# ba i (int2Word# x) s

{-# INLINE indexInt64Array# #-}
indexInt64Array# :: ByteArray# -> Int# -> Int64#
indexInt64Array# ba i = word2Int# (getElem64# (prim'unsafeCoerce ba) i)

{-# INLINE readInt64Array# #-}
readInt64Array# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Int64# #)
readInt64Array# ba i s = let !x = word2Int# (getElem64# ba i) in (# s, x #)

{-# INLINE writeInt64Array# #-}
writeInt64Array# :: MutableByteArray# s -> Int# -> Int64# -> State# s -> State# s
writeInt64Array# ba i x s = setElem64# ba i (int2Word# x) s

{-# INLINE indexWord8Array# #-}
indexWord8Array# :: ByteArray# -> Int# -> Word8#
indexWord8Array# ba i = getElem8# (prim'unsafeCoerce ba) i

{-# INLINE readWord8Array# #-}
readWord8Array# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Word8# #)
readWord8Array# ba i s = let !x = getElem8# ba i in (# s, x #)

{-# INLINE writeWord8Array# #-}
writeWord8Array# :: MutableByteArray# s -> Int# -> Word8# -> State# s -> State# s
writeWord8Array# ba i x s = setElem8# ba i x s

{-# INLINE indexWord16Array# #-}
indexWord16Array# :: ByteArray# -> Int# -> Word16#
indexWord16Array# ba i = getElem16# (prim'unsafeCoerce ba) i

{-# INLINE readWord16Array# #-}
readWord16Array# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Word16# #)
readWord16Array# ba i s = let !x = getElem16# ba i in (# s, x #)

{-# INLINE writeWord16Array# #-}
writeWord16Array# :: MutableByteArray# s -> Int# -> Word16# -> State# s -> State# s
writeWord16Array# ba i x s = setElem16# ba i x s

{-# INLINE indexWord32Array# #-}
indexWord32Array# :: ByteArray# -> Int# -> Word32#
indexWord32Array# ba i = getElem32# (prim'unsafeCoerce ba) i

{-# INLINE readWord32Array# #-}
readWord32Array# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Word32# #)
readWord32Array# ba i s = let !x = getElem32# ba i in (# s, x #)

{-# INLINE writeWord32Array# #-}
writeWord32Array# :: MutableByteArray# s -> Int# -> Word32# -> State# s -> State# s
writeWord32Array# ba i x s = setElem32# ba i x s

{-# INLINE indexWord64Array# #-}
indexWord64Array# :: ByteArray# -> Int# -> Word64#
indexWord64Array# ba i = getElem64# (prim'unsafeCoerce ba) i

{-# INLINE readWord64Array# #-}
readWord64Array# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Word64# #)
readWord64Array# ba i s = let !x = getElem64# ba i in (# s, x #)

{-# INLINE writeWord64Array# #-}
writeWord64Array# :: MutableByteArray# s -> Int# -> Word64# -> State# s -> State# s
writeWord64Array# ba i x s = setElem64# ba i x s

-- A ByteArray# is the MutableByteArray# itself, so neither direction copies.
{-# INLINE unsafeFreezeByteArray# #-}
unsafeFreezeByteArray# :: MutableByteArray# s -> State# s -> (# State# s, ByteArray# #)
unsafeFreezeByteArray# ba s = (# s, prim'unsafeCoerce ba #)

{-# INLINE unsafeThawByteArray# #-}
unsafeThawByteArray# :: ByteArray# -> State# s -> (# State# s, MutableByteArray# s #)
unsafeThawByteArray# ba s = (# s, prim'unsafeCoerce ba #)

{-# INLINE sizeofMutableByteArray# #-}
sizeofMutableByteArray# :: MutableByteArray# s -> Int#
sizeofMutableByteArray# ba = prim'bytesLen ba

{-# INLINE getSizeofMutableByteArray# #-}
getSizeofMutableByteArray# :: MutableByteArray# s -> State# s -> (# State# s, Int# #)
getSizeofMutableByteArray# ba s = (# s, prim'bytesLen ba #)

{-# INLINE sameMutableByteArray# #-}
sameMutableByteArray# :: MutableByteArray# s -> MutableByteArray# s -> Int#
sameMutableByteArray# a b = if prim'eqInt (prim'unsafeCoerce a) (prim'unsafeCoerce b) then 1# else 0#

{-# INLINE copyByteArray# #-}
copyByteArray# :: ByteArray# -> Int# -> MutableByteArray# s -> Int# -> Int# -> State# s -> State# s
copyByteArray# src = copyMutableByteArray# (prim'unsafeCoerce src)

build :: (forall b. (a -> b -> b) -> b -> b) -> [a]
build g = g (:) []

augment :: (forall b. (a -> b -> b) -> b -> b) -> [a] -> [a]
augment g xs = g (:) xs

{-# INLINE inline #-}
inline :: a -> a
inline x = x
