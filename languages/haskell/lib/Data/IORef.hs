-- Mutable references in IO (ADR 0049), made with the reference operations of the
-- intermediate representation.
module Data.IORef (IORef, newIORef, readIORef, writeIORef, modifyIORef, modifyIORef') where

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
