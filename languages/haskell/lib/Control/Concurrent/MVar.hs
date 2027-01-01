-- Control.Concurrent.MVar (ADR 0216). The functions mask as those of GHC do (ADR 0250).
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
swapMVar m new = mask_ $ do
  old <- takeMVar m
  putMVar m new
  return old

withMVar, withMVarMasked :: MVar a -> (a -> IO b) -> IO b
withMVar m io = mask $ \restore -> do
  a <- takeMVar m
  b <- restore (io a) `onException` putMVar m a
  putMVar m a
  return b
withMVarMasked m io = mask_ $ do
  a <- takeMVar m
  b <- io a `onException` putMVar m a
  putMVar m a
  return b

modifyMVar_, modifyMVarMasked_ :: MVar a -> (a -> IO a) -> IO ()
modifyMVar_ m io = mask $ \restore -> do
  a <- takeMVar m
  a' <- restore (io a) `onException` putMVar m a
  putMVar m a'
modifyMVarMasked_ m io = mask_ $ do
  a <- takeMVar m
  a' <- io a `onException` putMVar m a
  putMVar m a'

modifyMVar, modifyMVarMasked :: MVar a -> (a -> IO (a, b)) -> IO b
modifyMVar m io = mask $ \restore -> do
  a <- takeMVar m
  (a', b) <- restore (io a >>= evaluate) `onException` putMVar m a
  putMVar m a'
  return b
modifyMVarMasked m io = mask_ $ do
  a <- takeMVar m
  (a', b) <- (io a >>= evaluate) `onException` putMVar m a
  putMVar m a'
  return b
