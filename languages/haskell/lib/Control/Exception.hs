{-# LANGUAGE ExistentialQuantification #-}
-- Exceptions (ADR 0049, ADR 0069, ADR 0137, ADR 0190).
module Control.Exception
  ( Exception (..)
  , SomeException (..)
  , ErrorCall (..)
  , ArithException (..)
  , PatternMatchFail (..)
  , RecSelError (..)
  , RecConError (..)
  , NoMethodError (..)
  , IOErrorType (..)
  , IOException (..)
  , SomeAsyncException (..)
  , AsyncException (..)
  , BlockedIndefinitelyOnMVar (..)
  , BlockedIndefinitelyOnSTM (..)
  , asyncExceptionToException
  , asyncExceptionFromException
  , throw
  , throwIO
  , ioError
  , catch
  , catches
  , Handler (..)
  , catchJust
  , handle
  , handleJust
  , try
  , tryJust
  , evaluate
  , MaskingState (..)
  , getMaskingState
  , mask
  , mask_
  , uninterruptibleMask
  , uninterruptibleMask_
  , interruptible
  , allowInterrupt
  , bracket
  , bracket_
  , bracketOnError
  , finally
  , onException
  ) where

import GHC.Internal.Conc (BlockedIndefinitelyOnMVar (..))
import GHC.Internal.Exception

data Handler a = forall e. Exception e => Handler (e -> IO a)

instance Functor Handler where
  fmap f (Handler h) = Handler (\e -> fmap f (h e))

catches :: IO a -> [Handler a] -> IO a
catches io handlers = io `catch` \e -> foldr (try' e) (throwIO e) handlers
  where
    try' :: SomeException -> Handler a -> IO a -> IO a
    try' e (Handler h) next = case fromException e of
      Just x -> h x
      Nothing -> next

catchJust :: Exception e => (e -> Maybe b) -> IO a -> (b -> IO a) -> IO a
catchJust p io handler = io `catch` \e -> case p e of
  Nothing -> throwIO e
  Just b -> handler b

handle :: Exception e => (e -> IO a) -> IO a -> IO a
handle h io = catch io h

handleJust :: Exception e => (e -> Maybe b) -> (b -> IO a) -> IO a -> IO a
handleJust p h io = catchJust p io h

tryJust :: Exception e => (e -> Maybe b) -> IO a -> IO (Either b a)
tryJust p io = do
  r <- try io
  case r of
    Right v -> return (Right v)
    Left e -> case p e of
      Nothing -> throwIO e
      Just b -> return (Left b)

maskWith :: Int -> ((forall a. IO a -> IO a) -> IO b) -> IO b
maskWith level io = do
  prev <- prim'threadGetMask
  let next = if prev > level then prev else level
  _ <- prim'threadSetMask next
  let restore :: forall a. IO a -> IO a
      restore act = do
        cur <- prim'threadGetMask
        _ <- prim'threadSetMask prev
        if prev == 0 then prim'threadRaisePending 0 >> return () else return ()
        r <- prim'catch act (\se -> prim'threadSetMask cur >> prim'throwIO se)
        _ <- prim'threadSetMask cur
        return r
  r <- prim'catch (io restore) (\se -> prim'threadSetMask prev >> prim'throwIO se)
  _ <- prim'threadSetMask prev
  if prev == 0 then prim'threadRaisePending 0 >> return r else return r

maskWith'masked :: Int -> ((forall a. IO a -> IO a) -> IO b) -> IO b
maskWith'masked level io = prim'maskWith level (\prev -> io (prim'restoreMask prev))

mask, uninterruptibleMask :: ((forall a. IO a -> IO a) -> IO b) -> IO b
mask = maskWith 1
uninterruptibleMask = maskWith 2

mask_, uninterruptibleMask_ :: IO a -> IO a
mask_ io = mask (\_ -> io)
uninterruptibleMask_ io = uninterruptibleMask (\_ -> io)

interruptible :: IO a -> IO a
interruptible act = do
  prev <- prim'threadGetMask
  if prev == 1
    then do
      _ <- prim'threadSetMask 0
      _ <- prim'threadRaisePending 0
      r <- prim'catch act (\se -> prim'threadSetMask prev >> prim'throwIO se)
      _ <- prim'threadSetMask prev
      return r
    else act

allowInterrupt :: IO ()
allowInterrupt = interruptible (return ())

onException :: IO a -> IO b -> IO a
onException io what = io `catch` \e -> do
  _ <- what
  throwIO (e :: SomeException)

finally :: IO a -> IO b -> IO a
finally io sequel = mask $ \restore -> do
  r <- restore io `onException` sequel
  _ <- sequel
  return r

bracket :: IO a -> (a -> IO b) -> (a -> IO c) -> IO c
bracket before after thing = mask $ \restore -> do
  a <- before
  r <- restore (thing a) `onException` after a
  _ <- after a
  return r

bracket_ :: IO a -> IO b -> IO c -> IO c
bracket_ before after thing = bracket before (const after) (const thing)

bracketOnError :: IO a -> (a -> IO b) -> (a -> IO c) -> IO c
bracketOnError before after thing = do
  a <- before
  thing a `onException` after a

bracketOnError'masked :: IO a -> (a -> IO b) -> (a -> IO c) -> IO c
bracketOnError'masked before after thing =
  mask $ \restore -> bracketOnError before after (\a -> restore (thing a))
