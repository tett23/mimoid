-- Mutable references in IO (ADR 0049). The functions are builtins of the lowering.
module Data.IORef (IORef, newIORef, readIORef, writeIORef, modifyIORef, modifyIORef') where

data IORef a

newIORef :: a -> IO (IORef a)
readIORef :: IORef a -> IO a
writeIORef :: IORef a -> a -> IO ()
modifyIORef, modifyIORef' :: IORef a -> (a -> a) -> IO ()
