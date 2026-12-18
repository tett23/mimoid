-- Exceptions (ADR 0049, ADR 0069).
module Control.Exception
  ( ErrorCall (..)
  , SomeException
  , SomeAsyncException (..)
  , Exception (..)
  , catch
  , throwIO
  , throw
  , evaluate
  , onException
  ) where

import Unsafe.Coerce (unsafeCoerce)

data ErrorCall = ErrorCall String deriving (Eq, Show)
data SomeException
newtype SomeAsyncException = SomeAsyncException SomeException

instance Show SomeException where
  showsPrec _ _ = showString "<<SomeException>>"

instance Show SomeAsyncException where
  showsPrec _ _ = showString "<<SomeAsyncException>>"

class Show e => Exception e where
  toException :: e -> SomeException
  fromException :: SomeException -> Maybe e
  displayException :: e -> String
  toException e = unsafeCoerce e
  fromException se = Just (unsafeCoerce se)
  displayException e = show e

instance Exception SomeException where
  toException e = e
  fromException se = Just se
  displayException _ = "SomeException"

instance Exception ErrorCall where
  toException e = unsafeCoerce e
  fromException se = Just (unsafeCoerce se)
  displayException (ErrorCall s) = s

instance Exception SomeAsyncException where
  toException (SomeAsyncException e) = e
  fromException _ = Nothing

prim'catch :: IO a -> (SomeException -> IO a) -> IO a
prim'throwIO :: ErrorCall -> IO a

catch :: Exception e => IO a -> (e -> IO a) -> IO a
catch m h = prim'catch m (\se -> case fromException se of
  Just e -> h e
  Nothing -> prim'throwIO (unsafeCoerce se))

throwIO :: Exception e => e -> IO a
throwIO e = prim'throwIO (unsafeCoerce (toException e))

throw :: Exception e => e -> a
throw e = prim'error (displayException e)

evaluate :: a -> IO a
evaluate x = return () >>= \_ -> prim'seq x (return x)

onException :: IO a -> IO b -> IO a
onException io what = io `catch` \e -> do
  _ <- what
  throwIO (e :: SomeException)
