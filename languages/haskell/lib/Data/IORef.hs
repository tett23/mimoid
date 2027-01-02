{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE UnboxedTuples #-}
-- Mutable references in IO (ADR 0049, ADR 0069). The atomic functions hold the turn from the read
-- to the write, and evaluate nothing of the program there (ADR 0216, ADR 0250).
module Data.IORef
  ( IORef
  , newIORef
  , readIORef
  , writeIORef
  , modifyIORef
  , modifyIORef'
  , atomicModifyIORef
  , atomicModifyIORef'
  ) where

import GHC.Internal.Exception (prim'holdTurn)

data IORef a

prim'newIORef :: a -> IO (IORef a)
prim'readIORef :: IORef a -> IO a
prim'writeIORef :: IORef a -> a -> IO ()

newIORef :: a -> IO (IORef a)
newIORef x = prim'newIORef x

readIORef :: IORef a -> IO a
readIORef r = prim'readIORef r

writeIORef :: IORef a -> a -> IO ()
writeIORef r x = prim'writeIORef r x

modifyIORef :: IORef a -> (a -> a) -> IO ()
modifyIORef r f = readIORef r >>= \x -> writeIORef r (f x)

modifyIORef' :: IORef a -> (a -> a) -> IO ()
modifyIORef' r f = readIORef r >>= \x -> let y = f x in prim'seq y (writeIORef r y)

-- Each of the two is one function, not a chain of actions, which costs less (ADR 0196).

atomicModifyIORef :: IORef a -> (a -> (a, b)) -> IO b
atomicModifyIORef !r f = prim'holdTurn (IO (\w -> case readIORef r of
  IO get -> case get w of
    (# w1, a #) -> let (a', b) = f a in case writeIORef r a' of
      IO put -> case put w1 of (# w2, _ #) -> (# w2, b #)))

-- The turn is free again when the result is evaluated.
atomicModifyIORef' :: IORef a -> (a -> (a, b)) -> IO b
atomicModifyIORef' !r f = IO (\w -> case update of
  IO run -> case run w of (# w1, p #) -> case p of (_, b) -> prim'seq b (# w1, b #))
  where
    update = prim'holdTurn (IO (\w -> case readIORef r of
      IO get -> case get w of
        (# w1, a #) -> let p = case f a of q@(a', _) -> prim'seq a' q in case writeIORef r (fst p) of
          IO put -> case put w1 of (# w2, _ #) -> (# w2, p #)))
