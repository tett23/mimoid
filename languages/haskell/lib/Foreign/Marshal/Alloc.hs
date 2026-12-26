{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
{-# LANGUAGE CPP #-}
-- Foreign.Marshal.Alloc (ADR 0132, ADR 0184).
#ifdef MIMOID_FFI
module Foreign.Marshal.Alloc
  ( malloc
  , mallocBytes
  , calloc
  , callocBytes
  , realloc
  , reallocBytes
  , alloca
  , allocaBytes
  , allocaBytesAligned
  , free
  , finalizerFree
  ) where

import Foreign.Ptr (FunPtr, Ptr (..), castPtr)
import Foreign.Storable (Storable (..))
import GHC.Exts
  ( Addr# (..)
  , Int (..)
  , Int#
  , MutableByteArray#
  , RealWorld
  , newArray#
  , nullAddr#
  , newByteArray#
  , unsafeCoerce#
  )
import GHC.IO (IO (..))

prim'bytesCopy :: MutableByteArray# RealWorld -> Int# -> MutableByteArray# RealWorld -> Int# -> Int# -> IO ()
prim'bytesLen :: MutableByteArray# RealWorld -> Int#
prim'runIO :: IO a -> a
prim'seq :: a -> b -> b

allocAddr :: Int -> IO (Ptr a)
allocAddr (I# n) = IO $ \s0 ->
  case newByteArray# n s0 of
    (# s1, bs #) ->
      let slotCount = if I# n <= 64 then 8# else 0#
       in case newArray# slotCount (unsafeCoerce# nullAddr#) s1 of
            (# s2, slots #) -> (# s2, Ptr (Addr# bs slots 0#) #)

foreign import ccall unsafe "mimoid_ffi_malloc" mallocBytes :: Int -> IO (Ptr a)
foreign import ccall unsafe "mimoid_ffi_calloc" callocBytes :: Int -> IO (Ptr a)
foreign import ccall unsafe "mimoid_ffi_realloc" reallocBytes :: Ptr a -> Int -> IO (Ptr a)
foreign import ccall unsafe "mimoid_ffi_free" c_free :: Ptr a -> IO ()
foreign import ccall unsafe "mimoid_ffi_free_function" c_freeFunction :: IO (FunPtr (Ptr a -> IO ()))
foreign import ccall unsafe "mimoid_ffi_touch" touch :: Ptr a -> IO ()

-- C gets the address of the array, so the array stays alive until the action ends, and an
-- array of length 0 would look like C memory (ADR 0184).
allocaBytes :: Int -> (Ptr a -> IO b) -> IO b
allocaBytes n f = do
  p <- allocAddr (if n <= 0 then 1 else n)
  res <- f p
  touch p
  pure res

free :: Ptr a -> IO ()
free (Ptr (Addr# bs slots off)) =
  if I# (prim'bytesLen bs) == 0 then c_free (Ptr (Addr# bs slots off)) else pure ()

finalizerFree :: FunPtr (Ptr a -> IO ())
finalizerFree = prim'runIO c_freeFunction
#else
module Foreign.Marshal.Alloc
  ( malloc
  , mallocBytes
  , calloc
  , callocBytes
  , realloc
  , reallocBytes
  , alloca
  , allocaBytes
  , allocaBytesAligned
  , free
  ) where

import Data.Word (Word8)
import Foreign.Ptr (Ptr (..), castPtr)
import Foreign.Storable (Storable (..))
import GHC.Exts
  ( Addr# (..)
  , Int (..)
  , Int#
  , MutableByteArray#
  , RealWorld
  , newArray#
  , nullAddr#
  , newByteArray#
  , unsafeCoerce#
  )
import GHC.IO (IO (..))

prim'bytesCopy :: MutableByteArray# RealWorld -> Int# -> MutableByteArray# RealWorld -> Int# -> Int# -> IO ()
prim'bytesLen :: MutableByteArray# RealWorld -> Int#
prim'runIO :: IO a -> a
prim'seq :: a -> b -> b

allocAddr :: Int -> IO (Ptr a)
allocAddr (I# n) = IO $ \s0 ->
  case newByteArray# n s0 of
    (# s1, bs #) ->
      let slotCount = if I# n <= 64 then 8# else 0#
       in case newArray# slotCount (unsafeCoerce# nullAddr#) s1 of
            (# s2, slots #) -> (# s2, Ptr (Addr# bs slots 0#) #)

mallocBytes :: Int -> IO (Ptr a)
mallocBytes n = allocAddr (if n <= 0 then 0 else n)

callocBytes :: Int -> IO (Ptr a)
callocBytes n = mallocBytes n >>= \p -> zeroFrom p 0
  where
    zeroFrom p i =
      if i >= n then pure p else pokeByteOff (castPtr p) i (0 :: Word8) >> zeroFrom p (i + 1)

reallocBytes :: Ptr a -> Int -> IO (Ptr a)
reallocBytes (Ptr (Addr# oldBs _ oldOff)) newLen = do
  let n = if newLen <= 0 then 0 else newLen
  Ptr (Addr# newBs newSlots _) <- allocAddr n
  let oldLen = I# (prim'bytesLen oldBs) - I# oldOff
      copyLen = if oldLen < n then oldLen else n
  if copyLen > 0
    then
      let !(I# cLen) = copyLen
       in IO (\s0 ->
            prim'seq
              (prim'runIO (prim'bytesCopy newBs 0# oldBs oldOff cLen))
              (# s0, Ptr (Addr# newBs newSlots 0#) #))
    else pure (Ptr (Addr# newBs newSlots 0#))

allocaBytes :: Int -> (Ptr a -> IO b) -> IO b
allocaBytes n f = do
  p <- mallocBytes n
  res <- f p
  free p
  pure res

free :: Ptr a -> IO ()
free _ = pure ()
#endif

malloc :: Storable a => IO (Ptr a)
malloc = mallocFor undefined

mallocFor :: Storable a => a -> IO (Ptr a)
mallocFor x = mallocBytes (sizeOf x)

calloc :: Storable a => IO (Ptr a)
calloc = callocFor undefined

callocFor :: Storable a => a -> IO (Ptr a)
callocFor x = callocBytes (sizeOf x)

realloc :: Storable b => Ptr a -> IO (Ptr b)
realloc = reallocFor undefined

reallocFor :: Storable b => b -> Ptr a -> IO (Ptr b)
reallocFor x p = reallocBytes (castPtr p) (sizeOf x)

alloca :: Storable a => (Ptr a -> IO b) -> IO b
alloca = allocaFor undefined

allocaFor :: Storable a => a -> (Ptr a -> IO b) -> IO b
allocaFor x = allocaBytes (sizeOf x)

allocaBytesAligned :: Int -> Int -> (Ptr a -> IO b) -> IO b
allocaBytesAligned n _ = allocaBytes n
