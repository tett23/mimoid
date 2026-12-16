-- The state thread monad and its conversions from and to IO (ADR 0049, ADR 0069).
module Control.Monad.ST.Unsafe
  ( ST
  , runST
  , unsafeIOToST
  , unsafeSTToIO
  , unsafeInterleaveST
  ) where

newtype ST s a = ST (IO a)

prim'runIO :: IO a -> a

runST :: ST s a -> a
runST (ST m) = prim'runIO m

unsafeIOToST :: IO a -> ST s a
unsafeIOToST m = ST m

unsafeSTToIO :: ST s a -> IO a
unsafeSTToIO (ST m) = m

unsafeInterleaveST :: ST s a -> ST s a
unsafeInterleaveST st = return (runST st)

instance Functor (ST s) where
  fmap f (ST m) = ST (fmap f m)

instance Applicative (ST s) where
  pure x = ST (pure x)
  ST f <*> ST x = ST (f <*> x)

instance Monad (ST s) where
  ST m >>= k = ST (m >>= \a -> unsafeSTToIO (k a))
