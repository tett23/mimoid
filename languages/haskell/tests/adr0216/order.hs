-- I3: a value goes to one thread that waits, in the order in which the threads began to wait.
module Main where

import Control.Concurrent
import Control.Monad

main :: IO ()
main = do
  takers
  putters
  readersFirst
  functions
  pingPong

takers :: IO ()
takers = do
  m <- newEmptyMVar
  done <- newEmptyMVar
  forM_ [1 .. 5 :: Int] $ \i -> do
    _ <- forkIO (takeMVar m >>= \x -> putMVar done (i, x :: Int))
    threadDelay 2000
  forM_ [10, 20 .. 50] (putMVar m)
  replicateM 5 (takeMVar done) >>= print

putters :: IO ()
putters = do
  m <- newMVar (0 :: Int)
  forM_ [1 .. 5] $ \i -> forkIO (putMVar m i) >> threadDelay 2000
  replicateM 6 (takeMVar m) >>= print
  isEmptyMVar m >>= print

-- `readMVar` gets the value before the `takeMVar` that waited first.
readersFirst :: IO ()
readersFirst = do
  m <- newEmptyMVar
  done <- newEmptyMVar
  _ <- forkIO (takeMVar m >>= putMVar done . (,) "take")
  threadDelay 2000
  _ <- forkIO (readMVar m >>= putMVar done . (,) "read")
  threadDelay 2000
  putMVar m 'x'
  tryPutMVar m 'y' >>= print
  replicateM 2 (takeMVar done) >>= print
  tryReadMVar m >>= print

functions :: IO ()
functions = do
  m <- newMVar (1 :: Int)
  swapMVar m 2 >>= print
  modifyMVar_ m (return . (+ 1))
  modifyMVar m (\x -> return (x * 2, show x)) >>= putStrLn
  withMVar m print
  tryPutMVar m 9 >>= print
  tryTakeMVar m >>= print
  tryTakeMVar m >>= print
  tryReadMVar m >>= print
  n <- newMVar 5
  print (m == m, m == n)

pingPong :: IO ()
pingPong = do
  there <- newEmptyMVar
  back <- newEmptyMVar
  _ <- forkIO (replicateM_ 2000 (takeMVar there >>= putMVar back . (+ 1)))
  let go :: Int -> Int -> IO Int
      go 0 x = return x
      go n x = putMVar there x >> takeMVar back >>= go (n - 1)
  go 2000 0 >>= print
