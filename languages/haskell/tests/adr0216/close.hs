-- I1: `hClose` waits for the thread that reads.
module Main where

import Control.Concurrent
import System.IO

main :: IO ()
main = do
  done <- newEmptyMVar
  _ <- forkIO (hGetContents' stdin >>= putMVar done)
  threadDelay 20000
  putStrLn "closing"
  hFlush stdout
  hClose stdin
  takeMVar done >>= print
