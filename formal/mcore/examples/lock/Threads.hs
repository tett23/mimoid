-- | Two threads that hold the same lock, and the order in which they entered and left. It prints
-- one action of Lock.tla in each line (root ADR 0471).
module Main where

import Control.Concurrent
import Control.Concurrent.MVar

work :: MVar () -> MVar [String] -> MVar () -> Int -> IO ()
work lock record end t = do
  takeMVar lock
  note "Enter"
  threadDelay 50000
  note "Leave"
  putMVar lock ()
  putMVar end ()
  where
    note what = modifyMVar_ record (\ls -> return ((what ++ " " ++ show t) : ls))

main :: IO ()
main = do
  lock <- newMVar ()
  record <- newMVar []
  end <- newEmptyMVar
  _ <- forkIO (work lock record end 1)
  _ <- forkIO (work lock record end 2)
  takeMVar end
  takeMVar end
  ls <- takeMVar record
  mapM_ putStrLn (reverse ls)
