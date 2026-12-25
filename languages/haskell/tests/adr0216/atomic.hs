-- I11: a value that is evaluated during an update can wait, and no update is lost.
module Main where

import Control.Concurrent
import Control.Exception
import Control.Monad
import Data.IORef
import System.IO.Unsafe (unsafePerformIO)

slow :: Int -> Int
slow n = unsafePerformIO (yield >> return n)
{-# NOINLINE slow #-}

main :: IO ()
main = do
  r <- newIORef 0
  s <- newIORef 0
  done <- newEmptyMVar
  forM_ [1 .. 4 :: Int] $ \_ -> forkIO $ do
    replicateM_ 100 $ do
      atomicModifyIORef' r (\x -> (slow (x + 1), ()))
      atomicModifyIORef s (\x -> (slow (x + 1), ()))
    putMVar done ()
  replicateM_ 4 (takeMVar done)
  readIORef r >>= print
  readIORef s >>= print
  -- The result is evaluated, and after an exception the reference throws it.
  try (atomicModifyIORef' r (\x -> (x, error "result" :: Int))) >>= shown
  readIORef r >>= print
  try (atomicModifyIORef' r (\_ -> (error "value", 1 :: Int))) >>= shown
  try (readIORef r >>= evaluate) >>= shown
  where
    shown :: Either ErrorCall Int -> IO ()
    shown = putStrLn . either (\(ErrorCall e) -> "error " ++ e) show
