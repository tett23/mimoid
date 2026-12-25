-- I4: a function that C calls can wait, while other threads call C.
module Main where

import Control.Concurrent
import Control.Monad

foreign import ccall "call_back" callBack :: Int -> IO Int
foreign export ccall "hs_wait" hsWait :: Int -> IO Int

hsWait :: Int -> IO Int
hsWait n = do
  yield
  inner <- if n > 0 then callBack (n - 1) else return 0
  yield
  return (inner + n)

main :: IO ()
main = do
  done <- forM [1 .. 4] $ \i -> do
    m <- newEmptyMVar
    _ <- forkIO (replicateM 10 (callBack i) >>= putMVar m . sum)
    return m
  callBack 5 >>= print
  mapM takeMVar done >>= print
