-- The state thread monad and its conversions from and to IO (ADR 0049).
--
-- `ST s a` is an IO action that is run where its value is needed: `runST` calls the
-- action, and the references of Data.STRef are those of IO. The type parameter `s`
-- is not checked to keep the threads apart.
module Control.Monad.ST.Unsafe (ST, runST, unsafeIOToST, unsafeSTToIO) where

newtype ST s a = ST (IO a)

prim'runIO :: IO a -> a

runST :: ST s a -> a
runST (ST m) = prim'runIO m

unsafeIOToST :: IO a -> ST s a
unsafeIOToST m = ST m

unsafeSTToIO :: ST s a -> IO a
unsafeSTToIO (ST m) = m

instance Functor (ST s) where
  fmap f (ST m) = ST (fmap f m)

instance Applicative (ST s) where
  pure x = ST (pure x)
  ST f <*> ST x = ST (f <*> x)

instance Monad (ST s) where
  ST m >>= k = ST (m >>= \a -> unsafeSTToIO (k a))
