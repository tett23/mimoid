-- Control.Concurrent.MVar (ADR 0216). The functions here have no mask. Those at the end
-- are in their place where an exception can come from another thread (ADR 0250).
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

import Control.Exception (evaluate, mask, mask_, onException)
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

-- The masks are those of GHC.

swapMVar'masked :: MVar a -> a -> IO a
swapMVar'masked m new = mask_ (swapMVar m new)

withMVar'masked, withMVarMasked'masked :: MVar a -> (a -> IO b) -> IO b
withMVar'masked m io = mask $ \restore -> withMVar m (\a -> restore (io a))
withMVarMasked'masked = \m io -> mask_ (withMVarMasked m io)

modifyMVar_'masked, modifyMVarMasked_'masked :: MVar a -> (a -> IO a) -> IO ()
modifyMVar_'masked m io = mask $ \restore -> modifyMVar_ m (\a -> restore (io a))
modifyMVarMasked_'masked = \m io -> mask_ (modifyMVarMasked_ m io)

modifyMVar'masked, modifyMVarMasked'masked :: MVar a -> (a -> IO (a, b)) -> IO b
modifyMVar'masked m io = mask $ \restore -> modifyMVar m (\a -> restore (io a >>= evaluate))
modifyMVarMasked'masked = \m io -> mask_ (modifyMVarMasked m io)
