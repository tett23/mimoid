-- The threads of formal/HaskellThreads.tla (ADR 0475), on the real Conc.hs and the real threads.c.
-- Each thread asks C what to do next (r_next), does it, and tells with the next question how it
-- went.
module Main where

import Control.Concurrent
import Control.Exception
import Control.Monad
import Data.IORef
import System.IO.Unsafe (unsafePerformIO)

-- The innermost thunk that the thread evaluates (or 0), and the result of the operation before.
foreign import ccall "r_next" cNext :: Int -> Int -> IO Int
foreign import ccall "r_full" cFull :: Int -> Int -> IO Int
foreign import ccall "r_size" cSize :: Int -> IO Int

data Env = Env [MVar Int] (IORef [Int])

look :: Env -> IO ()
look (Env mvars _) = forM_ (zip [1 ..] mvars) $ \(m, v) -> tryReadMVar v >>= cFull m . maybe 0 id

loop :: Env -> Int -> Int -> IO ()
loop env k r = do
  look env
  op <- cNext k r
  let kind = op `mod` 16
      at = (op `div` 16) `mod` 16
  if kind == 0 then return () else do
    r' <- if k > 0 then step env kind at (op `div` 256) else do
      -- An exception goes through all thunks of the thread.
      x <- try (step env kind at (op `div` 256))
      case x of
        Right v -> return v
        Left BlockedIndefinitelyOnMVar -> return (-1)
    loop env k r'

step :: Env -> Int -> Int -> Int -> IO Int
step (Env mvars thunks) kind at value = case kind of
  1 -> yield >> return 1
  2 -> threadDelay 1 >> return 1
  3 -> takeMVar (mvars !! (at - 1))
  4 -> putMVar (mvars !! (at - 1)) value >> return 1
  5 -> readMVar (mvars !! (at - 1))
  6 -> do
    ts <- readIORef thunks
    _ <- evaluate (ts !! (at - 1))
    return 1
  -- Nothing: the thread comes to a safepoint.
  _ -> return 1

thunk :: Env -> Int -> Int
thunk env k = unsafePerformIO (loop env k 0 >> return k)
{-# NOINLINE thunk #-}

main :: IO ()
main = do
  n <- cSize 0
  ms <- cSize 1
  ks <- cSize 2
  mvars <- replicateM ms newEmptyMVar
  ref <- newIORef []
  let env = Env mvars ref
      thunks = map (thunk env) [1 .. ks]
  writeIORef ref thunks
  -- No thread may wait for a value that the others share and the model does not have.
  _ <- evaluate (length thunks)
  look env
  start <- evaluate (loop env 0 0)
  replicateM_ (n - 1) (forkIO start)
  start
