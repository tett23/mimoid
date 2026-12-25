{-# LANGUAGE ScopedTypeVariables #-}
-- Without threads, a transaction works, and one that waits ends with the exception.
import Control.Concurrent.STM
import Control.Exception

main :: IO ()
main = do
  a <- newTVarIO (20 :: Int)
  atomically (modifyTVar' a (+ 1) >> readTVar a >>= \x -> writeTVar a (x * 2))
  readTVarIO a >>= print
  r <- try (atomically (readTVar a >>= check . (> 100)))
  print (either (\(e :: BlockedIndefinitelyOnSTM) -> show e) show r)
  readTVarIO a >>= print
