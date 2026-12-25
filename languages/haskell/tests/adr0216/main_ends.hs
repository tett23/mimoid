-- I1: the program ends with `main`.
module Main where

import Control.Concurrent
import Control.Exception

main :: IO ()
main = do
  _ <- forkIO ((threadDelay 50000000 >> putStrLn "late") `finally` putStrLn "cleaned")
  threadDelay 10000
  threadDelay (-5)
  putStrLn "end"
