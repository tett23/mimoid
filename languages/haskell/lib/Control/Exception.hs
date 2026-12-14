-- Exceptions (ADR 0049). `catch` and `throwIO` are builtins of the lowering and handle
-- `ErrorCall` and `SomeException` only.
module Control.Exception (ErrorCall (..), SomeException, catch, throwIO, evaluate) where

data ErrorCall = ErrorCall String
data SomeException

catch :: IO a -> (SomeException -> IO a) -> IO a
throwIO :: ErrorCall -> IO a

evaluate :: a -> IO a
evaluate x = prim'seq x (return x)
