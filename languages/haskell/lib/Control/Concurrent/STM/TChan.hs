-- Control.Concurrent.STM.TChan (root ADR 0251).
module Control.Concurrent.STM.TChan
  ( TChan
  , newTChan
  , newTChanIO
  , newBroadcastTChan
  , newBroadcastTChanIO
  , dupTChan
  , cloneTChan
  , readTChan
  , tryReadTChan
  , peekTChan
  , tryPeekTChan
  , writeTChan
  , unGetTChan
  , isEmptyTChan
  ) where

import GHC.Internal.STM

type TVarList a = TVar (TList a)
data TList a = TNil | TCons a (TVarList a)
data TChan a = TChan (TVar (TVarList a)) (TVar (TVarList a))

instance Eq (TChan a) where
  TChan a _ == TChan b _ = a == b

newTChan :: STM (TChan a)
newTChan = do
  hole <- newTVar TNil
  r <- newTVar hole
  w <- newTVar hole
  return (TChan r w)

newTChanIO :: IO (TChan a)
newTChanIO = do
  hole <- newTVarIO TNil
  r <- newTVarIO hole
  w <- newTVarIO hole
  return (TChan r w)

newBroadcastTChan :: STM (TChan a)
newBroadcastTChan = do
  hole <- newTVar TNil
  r <- newTVar (error "reading from a TChan created by newBroadcastTChan; use dupTChan first")
  w <- newTVar hole
  return (TChan r w)

newBroadcastTChanIO :: IO (TChan a)
newBroadcastTChanIO = do
  hole <- newTVarIO TNil
  r <- newTVarIO (error "reading from a TChan created by newBroadcastTChan; use dupTChan first")
  w <- newTVarIO hole
  return (TChan r w)

dupTChan :: TChan a -> STM (TChan a)
dupTChan (TChan _ w) = do
  hole <- readTVar w
  r <- newTVar hole
  return (TChan r w)

cloneTChan :: TChan a -> STM (TChan a)
cloneTChan (TChan r w) = do
  pos <- readTVar r
  r' <- newTVar pos
  return (TChan r' w)

writeTChan :: TChan a -> a -> STM ()
writeTChan (TChan _ w) a = do
  old <- readTVar w
  new <- newTVar TNil
  writeTVar old (TCons a new)
  writeTVar w new

readTChan :: TChan a -> STM a
readTChan (TChan r _) = do
  headVar <- readTVar r
  xs <- readTVar headVar
  case xs of
    TNil -> retry
    TCons a tailVar -> do
      writeTVar r tailVar
      return a

tryReadTChan :: TChan a -> STM (Maybe a)
tryReadTChan c = fmap Just (readTChan c) `orElse` return Nothing

peekTChan :: TChan a -> STM a
peekTChan (TChan r _) = do
  headVar <- readTVar r
  xs <- readTVar headVar
  case xs of
    TNil -> retry
    TCons a _ -> return a

tryPeekTChan :: TChan a -> STM (Maybe a)
tryPeekTChan c = fmap Just (peekTChan c) `orElse` return Nothing

unGetTChan :: TChan a -> a -> STM ()
unGetTChan (TChan r _) a = do
  old <- readTVar r
  new <- newTVar (TCons a old)
  writeTVar r new

isEmptyTChan :: TChan a -> STM Bool
isEmptyTChan (TChan r _) = do
  headVar <- readTVar r
  xs <- readTVar headVar
  case xs of
    TNil -> return True
    TCons _ _ -> return False
