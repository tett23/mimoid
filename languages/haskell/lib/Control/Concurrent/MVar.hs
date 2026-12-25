-- Control.Concurrent.MVar (ADR 0216). No exception comes from another thread, so the functions
-- without a mask do the same as those with one.
module Control.Concurrent.MVar
  ( MVar
  , newEmptyMVar
  , newMVar
  , takeMVar
  , putMVar
  , readMVar
  , swapMVar
  , tryTakeMVar
  , tryPutMVar
  , isEmptyMVar
  , withMVar
  , withMVarMasked
  , modifyMVar_
  , modifyMVar
  , modifyMVarMasked_
  , modifyMVarMasked
  , tryReadMVar
  ) where

import Control.Exception (evaluate, onException)
import GHC.Internal.Conc

swapMVar :: MVar a -> a -> IO a
swapMVar m new = do
  old <- takeMVar m
  putMVar m new
  return old

withMVar, withMVarMasked :: MVar a -> (a -> IO b) -> IO b
withMVar m io = do
  a <- takeMVar m
  b <- io a `onException` putMVar m a
  putMVar m a
  return b
withMVarMasked = withMVar

modifyMVar_, modifyMVarMasked_ :: MVar a -> (a -> IO a) -> IO ()
modifyMVar_ m io = do
  a <- takeMVar m
  a' <- io a `onException` putMVar m a
  putMVar m a'
modifyMVarMasked_ = modifyMVar_

modifyMVar, modifyMVarMasked :: MVar a -> (a -> IO (a, b)) -> IO b
modifyMVar m io = do
  a <- takeMVar m
  (a', b) <- (io a >>= evaluate) `onException` putMVar m a
  putMVar m a'
  return b
modifyMVarMasked = modifyMVar
