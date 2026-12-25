-- Control.Concurrent.STM.TVar (ADR 0251), with the names of stm 2.5.3.1 but for `mkWeakTVar`.
module Control.Concurrent.STM.TVar
  ( TVar
  , newTVar
  , newTVarIO
  , readTVar
  , readTVarIO
  , writeTVar
  , modifyTVar
  , modifyTVar'
  , stateTVar
  , swapTVar
  , registerDelay
  ) where

import GHC.Internal.STM

modifyTVar :: TVar a -> (a -> a) -> STM ()
modifyTVar var f = readTVar var >>= writeTVar var . f

modifyTVar' :: TVar a -> (a -> a) -> STM ()
modifyTVar' var f = do
  x <- readTVar var
  writeTVar var $! f x

stateTVar :: TVar s -> (s -> (a, s)) -> STM a
stateTVar var f = do
  s <- readTVar var
  case f s of
    (a, s') -> writeTVar var s' >> return a

swapTVar :: TVar a -> a -> STM a
swapTVar var new = do
  old <- readTVar var
  writeTVar var new
  return old
