-- I6: when every thread waits, each one that waits for an `MVar` gets an exception.
module Main where

import Control.Concurrent
import Control.Exception

main :: IO ()
main = do
  m <- newEmptyMVar :: IO (MVar Int)
  try (takeMVar m) >>= \r -> case r of
    Left BlockedIndefinitelyOnMVar -> putStrLn "main"
    Right n -> print n
  -- The thread is out of the `MVar`, so it does not take this value.
  putMVar m 1
  takeMVar m >>= print
  full <- newMVar 'a'
  try (putMVar full 'b') >>= print . either (\e -> show (e :: BlockedIndefinitelyOnMVar)) show
  takeMVar full >>= print
  tryTakeMVar full >>= print
  print (fmap (const ()) (fromException (toException BlockedIndefinitelyOnMVar) :: Maybe BlockedIndefinitelyOnMVar))
  takeMVar m >>= print
