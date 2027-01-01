-- Control.Concurrent.STM.TQueue (root ADR 0251).
module Control.Concurrent.STM.TQueue
  ( TQueue
  , newTQueue
  , newTQueueIO
  , readTQueue
  , tryReadTQueue
  , peekTQueue
  , tryPeekTQueue
  , writeTQueue
  , unGetTQueue
  , isEmptyTQueue
  ) where

import GHC.Internal.STM

data TQueue a = TQueue (TVar [a]) (TVar [a])

instance Eq (TQueue a) where
  TQueue a _ == TQueue b _ = a == b

newTQueue :: STM (TQueue a)
newTQueue = do
  r <- newTVar []
  w <- newTVar []
  return (TQueue r w)

newTQueueIO :: IO (TQueue a)
newTQueueIO = do
  r <- newTVarIO []
  w <- newTVarIO []
  return (TQueue r w)

writeTQueue :: TQueue a -> a -> STM ()
writeTQueue (TQueue _ w) a = do
  xs <- readTVar w
  writeTVar w (a : xs)

readTQueue :: TQueue a -> STM a
readTQueue (TQueue r w) = do
  xs <- readTVar r
  case xs of
    x : xs' -> do
      writeTVar r xs'
      return x
    [] -> do
      ys <- readTVar w
      case ys of
        [] -> retry
        _ -> do
          let (x : xs') = reverse ys
          writeTVar w []
          writeTVar r xs'
          return x

tryReadTQueue :: TQueue a -> STM (Maybe a)
tryReadTQueue q = fmap Just (readTQueue q) `orElse` return Nothing

peekTQueue :: TQueue a -> STM a
peekTQueue q = do
  x <- readTQueue q
  unGetTQueue q x
  return x

tryPeekTQueue :: TQueue a -> STM (Maybe a)
tryPeekTQueue q = fmap Just (peekTQueue q) `orElse` return Nothing

unGetTQueue :: TQueue a -> a -> STM ()
unGetTQueue (TQueue r _) a = do
  xs <- readTVar r
  writeTVar r (a : xs)

isEmptyTQueue :: TQueue a -> STM Bool
isEmptyTQueue (TQueue r w) = do
  xs <- readTVar r
  case xs of
    _ : _ -> return False
    [] -> do
      ys <- readTVar w
      case ys of
        [] -> return True
        _ : _ -> return False
