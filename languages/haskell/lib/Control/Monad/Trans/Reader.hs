-- Made from Control/Monad/Trans/Reader.hs of transformers 0.6.1.1 by
-- scripts/import-transformers.sh and scripts/transformers.patch (ADR 0201). Do not edit.
--
-- Copyright   :  (c) Andy Gill 2001,
--                (c) Oregon Graduate Institute of Science and Technology, 2001
-- License     :  BSD-style (see NOTICE)

module Control.Monad.Trans.Reader (
    Reader,
    reader,
    runReader,
    mapReader,
    withReader,
    ReaderT(..),
    mapReaderT,
    withReaderT,
    ask,
    local,
    asks,
    liftCallCC,
    liftCatch,
    ) where

import Control.Monad.IO.Class
import Control.Monad.Signatures
import Control.Monad.Trans.Class

import Data.Functor.Contravariant

import Data.Functor.Identity

import Control.Applicative
import Control.Monad

import qualified Control.Monad.Fail as Fail

import Control.Monad.Fix

import Control.Monad.Zip (MonadZip(mzipWith))

type Reader r = ReaderT r Identity

reader :: (Monad m) => (r -> a) -> ReaderT r m a
reader f = ReaderT (return . f)
{-# INLINE reader #-}

runReader
    :: Reader r a
    -> r
    -> a
runReader m = runIdentity . runReaderT m
{-# INLINE runReader #-}

mapReader :: (a -> b) -> Reader r a -> Reader r b
mapReader f = mapReaderT (Identity . f . runIdentity)
{-# INLINE mapReader #-}

withReader
    :: (r' -> r)
    -> Reader r a
    -> Reader r' a
withReader = withReaderT
{-# INLINE withReader #-}

newtype ReaderT r m a = ReaderT { runReaderT :: r -> m a }

mapReaderT :: (m a -> n b) -> ReaderT r m a -> ReaderT r n b
mapReaderT f m = ReaderT $ f . runReaderT m
{-# INLINE mapReaderT #-}

withReaderT
    :: (r' -> r)
    -> ReaderT r m a
    -> ReaderT r' m a
withReaderT f m = ReaderT $ runReaderT m . f
{-# INLINE withReaderT #-}

instance (Functor m) => Functor (ReaderT r m) where
    {-# SPECIALIZE instance Functor (ReaderT r Identity) #-}
    fmap f  = mapReaderT (fmap f)
    {-# INLINE fmap #-}

    x <$ v = mapReaderT (x <$) v
    {-# INLINE (<$) #-}

instance (Applicative m) => Applicative (ReaderT r m) where
    {-# SPECIALIZE instance Applicative (ReaderT r Identity) #-}
    pure    = liftReaderT . pure
    {-# INLINE pure #-}
    f <*> v = ReaderT $ \ r -> runReaderT f r <*> runReaderT v r
    {-# INLINE (<*>) #-}

    u *> v = ReaderT $ \ r -> runReaderT u r *> runReaderT v r
    {-# INLINE (*>) #-}
    u <* v = ReaderT $ \ r -> runReaderT u r <* runReaderT v r
    {-# INLINE (<*) #-}

    liftA2 f x y = ReaderT $ \ r -> liftA2 f (runReaderT x r) (runReaderT y r)
    {-# INLINE liftA2 #-}

instance (Alternative m) => Alternative (ReaderT r m) where
    empty   = liftReaderT empty
    {-# INLINE empty #-}
    m <|> n = ReaderT $ \ r -> runReaderT m r <|> runReaderT n r
    {-# INLINE (<|>) #-}

instance (Monad m) => Monad (ReaderT r m) where
    {-# SPECIALIZE instance Monad (ReaderT r Identity) #-}

    m >>= k  = ReaderT $ \ r -> do
        a <- runReaderT m r
        runReaderT (k a) r
    {-# INLINE (>>=) #-}

    (>>) = (*>)

    {-# INLINE (>>) #-}

instance (Fail.MonadFail m) => Fail.MonadFail (ReaderT r m) where
    fail msg = lift (Fail.fail msg)
    {-# INLINE fail #-}

instance (MonadPlus m) => MonadPlus (ReaderT r m) where
    mzero       = lift mzero
    {-# INLINE mzero #-}
    m `mplus` n = ReaderT $ \ r -> runReaderT m r `mplus` runReaderT n r
    {-# INLINE mplus #-}

instance (MonadFix m) => MonadFix (ReaderT r m) where
    mfix f = ReaderT $ \ r -> mfix $ \ a -> runReaderT (f a) r
    {-# INLINE mfix #-}

instance MonadTrans (ReaderT r) where
    lift   = liftReaderT
    {-# INLINE lift #-}

instance (MonadIO m) => MonadIO (ReaderT r m) where
    liftIO = lift . liftIO
    {-# INLINE liftIO #-}

instance (MonadZip m) => MonadZip (ReaderT r m) where
    mzipWith f (ReaderT m) (ReaderT n) = ReaderT $ \ a ->
        mzipWith f (m a) (n a)
    {-# INLINE mzipWith #-}

instance Contravariant m => Contravariant (ReaderT r m) where
    contramap f = ReaderT . fmap (contramap f) . runReaderT
    {-# INLINE contramap #-}

liftReaderT :: m a -> ReaderT r m a
liftReaderT m = ReaderT (const m)
{-# INLINE liftReaderT #-}

ask :: (Monad m) => ReaderT r m r
ask = ReaderT return
{-# INLINE ask #-}
{-# SPECIALIZE ask :: ReaderT r Identity r #-}

local
    :: (r -> r)
    -> ReaderT r m a
    -> ReaderT r m a
local = withReaderT
{-# INLINE local #-}

asks :: (Monad m)
    => (r -> a)
    -> ReaderT r m a
asks f = ReaderT (return . f)
{-# INLINE asks #-}
{-# SPECIALIZE asks :: (r -> a) -> ReaderT r Identity a #-}

liftCallCC :: CallCC m a b -> CallCC (ReaderT r m) a b
liftCallCC callCC f = ReaderT $ \ r ->
    callCC $ \ c ->
    runReaderT (f (ReaderT . const . c)) r
{-# INLINE liftCallCC #-}

liftCatch :: Catch e m a -> Catch e (ReaderT r m) a
liftCatch f m h =
    ReaderT $ \ r -> f (runReaderT m r) (\ e -> runReaderT (h e) r)
{-# INLINE liftCatch #-}
