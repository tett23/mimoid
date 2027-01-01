-- I8 and I3 of ADR 0216: a value of an `MVar` goes to exactly one taker, whenever the turn passes.
module Main where

import Control.Concurrent
import Control.Monad
import Data.List (sort)

threads, rounds :: Int
threads = 4
rounds = 50

main :: IO ()
main = do
  counter
  delivery "take and put" putMVar takeMVar
  delivery "try" (\m x -> retrying (fmap (\ok -> if ok then Just () else Nothing) (tryPutMVar m x))) (retrying . tryTakeMVar)
  readers
  modified

retrying :: IO (Maybe a) -> IO a
retrying io = io >>= maybe (yield >> retrying io) return

together :: [IO a] -> IO [a]
together actions = do
  ends <- forM actions $ \action -> do
    end <- newEmptyMVar
    _ <- forkIO (action >>= putMVar end)
    return end
  mapM takeMVar ends

counter :: IO ()
counter = do
  m <- newMVar (0 :: Int)
  _ <- together (replicate threads (replicateM_ rounds (takeMVar m >>= \x -> putMVar m $! x + 1)))
  takeMVar m >>= print

delivery :: String -> (MVar Int -> Int -> IO ()) -> (MVar Int -> IO Int) -> IO ()
delivery name put get = do
  m <- newEmptyMVar
  let puts = [[] <$ forM_ [1 .. rounds] (\i -> put m (t * rounds + i)) | t <- [0 .. threads - 1]]
  taken <- together (puts ++ replicate threads (replicateM rounds (get m)))
  putStrLn (name ++ ": " ++ show (sort (concat taken) == [1 .. threads * rounds]))
  isEmptyMVar m >>= print

-- Every `readMVar` gets a value that was put, and takes none.
readers :: IO ()
readers = do
  m <- newEmptyMVar
  let puts = [[] <$ forM_ [1 .. rounds] (putMVar m)]
      takes = [replicateM (rounds - 1) (takeMVar m)]
  results <- together (puts ++ takes ++ replicate threads (replicateM 5 (readMVar m)))
  print (results !! 1 == [1 .. rounds - 1])
  print (all (all (\x -> x >= 1 && x <= rounds)) (drop 2 results))
  takeMVar m >>= print

modified :: IO ()
modified = do
  m <- newMVar (0 :: Int)
  _ <- together (replicate threads (replicateM_ rounds (modifyMVar_ m (return . (+ 1)))))
  readMVar m >>= print
