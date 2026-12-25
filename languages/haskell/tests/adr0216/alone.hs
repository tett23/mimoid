-- I10: without threads and processes, `MVar` works and the others are exceptions.
module Main where

import Control.Concurrent
import Control.Exception
import System.Process

main :: IO ()
main = do
  m <- newMVar (1 :: Int)
  modifyMVar_ m (return . (+ 1))
  takeMVar m >>= print
  try (takeMVar m) >>= print . either (\e -> show (e :: BlockedIndefinitelyOnMVar)) show
  r <- try (forkIO (putStrLn "child"))
  putStrLn (either (\e -> show (e :: IOException)) (const "forked") r)
  try (callProcess "true" []) >>= putStrLn . either (\e -> show (e :: IOException)) (const "called")
  yield
  threadDelay 30000
  print rtsSupportsBoundThreads
  getNumCapabilities >>= print
