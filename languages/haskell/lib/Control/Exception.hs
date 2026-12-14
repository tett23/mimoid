-- Exceptions (ADR 0049). `error` and failed pattern matches throw an `ErrorCall`;
-- `catch` passes any exception to its handler as a `SomeException`.
module Control.Exception (ErrorCall (..), SomeException, catch, throwIO, evaluate) where

data ErrorCall = ErrorCall String
data SomeException

prim'catch :: IO a -> (SomeException -> IO a) -> IO a
prim'throwIO :: ErrorCall -> IO a

catch :: IO a -> (SomeException -> IO a) -> IO a
catch m h = prim'catch m h

throwIO :: ErrorCall -> IO a
throwIO e = prim'throwIO e

evaluate :: a -> IO a
evaluate x = return () >>= \_ -> prim'seq x (return x)
