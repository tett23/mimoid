-- I4: an exception that a thread does not catch ends only this thread.
module Main where

import Control.Concurrent
import Control.Exception
import System.Exit
import System.IO

main :: IO ()
main = do
  _ <- forkIO (error "boom")
  threadDelay 2000
  _ <- forkIO (exitWith (ExitFailure 3))
  threadDelay 2000
  _ <- forkIO (throwIO ThreadKilled)
  _ <- forkIO (newEmptyMVar >>= takeMVar)
  threadDelay 2000
  hFlush stderr
  putStrLn "end"
