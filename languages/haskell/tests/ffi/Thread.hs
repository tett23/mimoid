module Main where

import Foreign.C.Types
import Foreign.Ptr

foreign import ccall safe "in_thread" inThread :: FunPtr (CInt -> IO CInt) -> IO CInt
foreign import ccall "&hs_named" namedPtr :: FunPtr (CInt -> IO CInt)
foreign export ccall hs_named :: CInt -> IO CInt

hs_named :: CInt -> IO CInt
hs_named = pure

main :: IO ()
main = inThread namedPtr >>= print
