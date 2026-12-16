-- Mutable references in IO (ADR 0049, ADR 0069).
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

atomicModifyIORef :: IORef a -> (a -> (a, b)) -> IO b
atomicModifyIORef r f = do
  a <- readIORef r
  let (a', b) = f a
  writeIORef r a'
  return b

atomicModifyIORef' :: IORef a -> (a -> (a, b)) -> IO b
atomicModifyIORef' r f = do
  a <- readIORef r
  case f a of
    (a', b) -> prim'seq a' (writeIORef r a' >> return b)
