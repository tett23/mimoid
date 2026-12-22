module Main where

import Foreign.C.Types

foreign import ccall safe "call_named" callNamed :: CInt -> IO CInt
foreign export ccall hs_named :: CInt -> IO CInt

hs_named :: CInt -> IO CInt
hs_named n = if n > 0 then error "from the callback" else pure n

main :: IO ()
main = do
  callNamed 1 >>= print
  putStrLn "not reached"
