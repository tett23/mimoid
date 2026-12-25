-- I5: a value that another thread evaluates is waited for.
module Main where

import Control.Concurrent
import Control.Monad
import System.IO.Unsafe (unsafePerformIO)

shared :: Int
shared = unsafePerformIO (threadDelay 20000 >> putStrLn "once" >> return 5)
{-# NOINLINE shared #-}

main :: IO ()
main = do
  c <- newEmptyMVar
  done <- newEmptyMVar
  let t = unsafePerformIO (takeMVar c) :: Int
  _ <- forkIO (putMVar done $! t)
  _ <- forkIO (putMVar done $! t - 1)
  yield
  putMVar c 7
  replicateM 2 (takeMVar done) >>= print . sum
  -- A value of the top level.
  forM_ [1 .. 3 :: Int] $ \i -> forkIO (putMVar done $! shared + i)
  replicateM 3 (takeMVar done) >>= print . sum
  -- A thread that has the turn again before the value is there waits again.
  e <- newEmptyMVar
  let u = unsafePerformIO (takeMVar e) :: Int
  forM_ [1 .. 3 :: Int] $ \_ -> forkIO (putMVar done $! u)
  replicateM_ 5 yield
  threadDelay 5000
  putMVar e 1
  replicateM 3 (takeMVar done) >>= print
