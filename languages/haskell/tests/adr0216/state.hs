-- I4: the depth, the stack, the thunks under evaluation and the exceptions of a thread are its own.
module Main where

import Control.Concurrent
import Control.Exception
import Control.Monad
import System.IO.Unsafe (unsafePerformIO)

-- Not a tail call, and a wait in the middle of the recursion.
count :: MVar () -> MVar () -> Int -> Int
count _ _ 0 = 0
count mine other n
  | n `mod` 20000 == 0 = pass n `seq` (1 + count mine other (n - 1))
  | otherwise = 1 + count mine other (n - 1)
  where
    pass k = unsafePerformIO (putMVar other () >> takeMVar mine >> return k)

main :: IO ()
main = do
  a <- newEmptyMVar
  b <- newEmptyMVar
  done <- newEmptyMVar
  _ <- forkIO (evaluate (count a b 100000) >>= putMVar done)
  evaluate (count b a 100000) >>= print
  takeMVar done >>= print
  -- An exception that is on its way in one thread does not reach another one.
  results <- forM [1 .. 4 :: Int] $ \i -> do
    r <- newEmptyMVar
    _ <- forkIO $ do
      x <- try ((yield >> throwIO (userError (show i))) `finally` yield)
      putMVar r (either (\e -> show (e :: IOException)) (const "none") x)
    return r
  mapM takeMVar results >>= print
  r <- newEmptyMVar
  _ <- forkFinally (evaluate (length [1 .. 10 :: Int])) (putMVar r . either (const 0) id)
  takeMVar r >>= print
  me <- myThreadId
  other <- newEmptyMVar >>= \m -> forkIO (myThreadId >>= putMVar m) >>= \t -> fmap ((,) t) (takeMVar m)
  print (fst other == snd other, me == fst other, me < fst other)
