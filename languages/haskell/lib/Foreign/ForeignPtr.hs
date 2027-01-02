{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE MagicHash #-}
-- Foreign.ForeignPtr (ADR 0184). A finalizer runs when `finalizeForeignPtr` asks for it, or
-- at the end of the program.
module Foreign.ForeignPtr
  ( ForeignPtr
  , FinalizerPtr
  , newForeignPtr
  , newForeignPtr_
  , addForeignPtrFinalizer
  , withForeignPtr
  , finalizeForeignPtr
  , touchForeignPtr
  , unsafeForeignPtrToPtr
  , castForeignPtr
  , plusForeignPtr
  , mallocForeignPtr
  , mallocForeignPtrBytes
  , mallocForeignPtrArray
  ) where

import Data.IORef (IORef, newIORef, readIORef, writeIORef)
import Foreign.Marshal.Alloc (allocaBytes)
import Foreign.Ptr (FunPtr, Ptr (..), plusPtr)
import Foreign.Storable (Storable (..))
import GHC.ForeignPtr
import GHC.Internal.Exception (prim'holdTurn)

type FinalizerPtr a = FunPtr (Ptr a -> IO ())

newForeignPtr :: FinalizerPtr a -> Ptr a -> IO (ForeignPtr a)
newForeignPtr f p = newForeignPtr_ p >>= \fp -> addForeignPtrFinalizer f fp >> pure fp

newForeignPtr_ :: Ptr a -> IO (ForeignPtr a)
addForeignPtrFinalizer :: FinalizerPtr a -> ForeignPtr a -> IO ()
finalizeForeignPtr :: ForeignPtr a -> IO ()
touchForeignPtr :: ForeignPtr a -> IO ()

foreign import ccall unsafe "mimoid_ffi_add_finalizer" c_add :: FinalizerPtr a -> Ptr a -> IO Int
foreign import ccall unsafe "mimoid_ffi_run_finalizer" c_run :: Int -> IO ()

newForeignPtr_ (Ptr a) = newIORef [] >>= \r -> pure (ForeignPtr a (FinalizedForeignPtr r))

addForeignPtrFinalizer f (ForeignPtr a c) = case c of
  PlainForeignPtr -> error "addForeignPtrFinalizer: the memory belongs to a ByteString"
  FinalizedForeignPtr !r -> do
    h <- c_add f (Ptr a)
    prim'holdTurn (readIORef r >>= \hs -> writeIORef r (h : hs))

finalizeForeignPtr (ForeignPtr _ c) = case c of
  PlainForeignPtr -> pure ()
  FinalizedForeignPtr !r -> do
    -- Each finalizer runs once, in the thread that took it out of the list.
    hs <- prim'holdTurn (readIORef r >>= \hs -> writeIORef r [] >> return hs)
    mapM_ c_run hs

touchForeignPtr (ForeignPtr a _) = touchAddr# a

withForeignPtr :: ForeignPtr a -> (Ptr a -> IO b) -> IO b
withForeignPtr fp f = f (unsafeForeignPtrToPtr fp) >>= \r -> touchForeignPtr fp >> pure r

unsafeForeignPtrToPtr :: ForeignPtr a -> Ptr a
unsafeForeignPtrToPtr (ForeignPtr a _) = Ptr a

castForeignPtr :: ForeignPtr a -> ForeignPtr b
castForeignPtr (ForeignPtr a c) = ForeignPtr a c

plusForeignPtr :: ForeignPtr a -> Int -> ForeignPtr b
plusForeignPtr (ForeignPtr a c) n = case plusPtr (Ptr a) n of
  Ptr b -> ForeignPtr b c

mallocForeignPtr :: Storable a => IO (ForeignPtr a)
mallocForeignPtr = mallocForeignPtrArray 1

-- The array of `allocaBytes` lives as long as something refers to it.
mallocForeignPtrBytes :: Int -> IO (ForeignPtr a)
mallocForeignPtrBytes n = allocaBytes n newForeignPtr_

mallocForeignPtrArray :: Storable a => Int -> IO (ForeignPtr a)
mallocForeignPtrArray = mallocFor undefined

mallocFor :: Storable b => b -> Int -> IO (ForeignPtr b)
mallocFor x n = mallocForeignPtrBytes (n * sizeOf x)
