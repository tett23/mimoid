{-# LANGUAGE CApiFFI #-}
-- I6: each finalizer runs once.
module Main where

import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types
import Foreign.ForeignPtr
import Foreign.Ptr
import Foreign.StablePtr

data Thing

foreign import ccall "say" c_say :: CString -> IO ()
foreign import ccall "thing_new" thingNew :: CInt -> IO (Ptr Thing)
foreign import capi "ffi.h thing_number" thingNumber :: ConstPtr Thing -> IO CInt
foreign import capi "ffi.h &thing_free" thingFree :: FunPtr (Ptr Thing -> IO ())
foreign import ccall "&thing_free" thingFree' :: FunPtr (Ptr Thing -> IO ())
foreign import ccall safe "call_named" callNamed :: CInt -> IO CInt
foreign export ccall hs_named :: CInt -> IO CInt

hs_named :: CInt -> IO CInt
hs_named n = do
  sp <- newStablePtr (replicate (fromIntegral n) 'x')
  s <- deRefStablePtr (castPtrToStablePtr (castStablePtrToPtr sp)) :: IO String
  freeStablePtr sp
  pure (fromIntegral (length s))

say :: String -> IO ()
say s = withCString s c_say

main :: IO ()
main = do
  a <- thingNew 1 >>= newForeignPtr thingFree
  b <- thingNew 2 >>= newForeignPtr thingFree'
  withForeignPtr a (thingNumber . ConstPtr) >>= say . show
  finalizeForeignPtr a
  finalizeForeignPtr a
  say "finalized 1"
  withForeignPtr b (thingNumber . ConstPtr) >>= say . show
  callNamed 12 >>= say . show
  say "end of main"
  touchForeignPtr b
