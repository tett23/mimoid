{-# LANGUAGE CApiFFI #-}
-- I2, I3, I4, I12: how often and when C functions run, and calls back into Haskell.
module Main where

import Foreign.C.Error
import Foreign.C.Types
import Foreign.Ptr

foreign import ccall unsafe "tick" tick :: IO ()
foreign import ccall unsafe "ticks" ticks :: IO CInt
foreign import ccall unsafe "counted" counted :: CInt -> CInt
foreign import capi safe "ffi.h call_many" callMany :: FunPtr (CInt -> IO CInt) -> CInt -> IO CInt
foreign import ccall safe "call_named" callNamed :: CInt -> IO CInt
foreign import ccall "&hs_step" stepPtr :: FunPtr (CInt -> IO CInt)
foreign import ccall "&hs_nested" nestedPtr :: FunPtr (CInt -> IO CInt)
foreign import capi "ffi.h fail_with_enoent" failWithEnoent :: IO CInt

foreign export ccall "hs_step" step :: CInt -> IO CInt
foreign export ccall "hs_nested" nested :: CInt -> IO CInt
foreign export ccall hs_named :: CInt -> CInt

step :: CInt -> IO CInt
step n = pure (sum (map fromIntegral (filter even [1 .. fromIntegral n `mod` 40 :: Int])))

-- Haskell, C, Haskell, C, Haskell.
nested :: CInt -> IO CInt
nested n = callMany stepPtr n >>= \s -> callNamed (s + n)

hs_named :: CInt -> CInt
hs_named x = x * 2 + 1

main :: IO ()
main = do
  tick >> tick >> tick
  ticks >>= print
  let once = counted 10
      never = counted 20
      pair = (once, never)
  print (fst pair + fst pair)
  ticks >>= print
  let before = map show [1 .. 200 :: Int]
  print (length (concat before))
  callMany stepPtr 1000 >>= print
  callMany nestedPtr 50 >>= print
  print (length (concat before), last before)
  _ <- failWithEnoent
  putStrLn (concat (replicate 3 "written before the errno is read; "))
  e <- getErrno
  print (e == eNOENT)
