-- Control.Monad.Zip (ADR 0197), from base 4.20.2.0.
module Control.Monad.Zip where

import Control.Monad (liftM)
import Data.Functor.Identity (Identity (..))
import qualified Data.Functor
import qualified Data.List.NonEmpty as NE
import Data.Monoid (Alt (..), Dual, First, Last, Product, Sum)
import Data.Ord (Down)
import Data.Proxy (Proxy (..))
import Data.Tuple (Solo (..))

class Monad m => MonadZip m where
  {-# MINIMAL mzip | mzipWith #-}

  mzip :: m a -> m b -> m (a, b)
  mzip = mzipWith (,)

  mzipWith :: (a -> b -> c) -> m a -> m b -> m c
  mzipWith f ma mb = liftM (uncurry f) (mzip ma mb)

  munzip :: m (a, b) -> (m a, m b)
  munzip mab = (liftM fst mab, liftM snd mab)

instance MonadZip [] where
  mzip = zip
  mzipWith = zipWith
  munzip = unzip

instance MonadZip NonEmpty where
  mzip = NE.zip
  mzipWith = NE.zipWith
  munzip = Data.Functor.unzip

instance MonadZip Identity where
  mzipWith f a b = a >>= \x -> b >>= \y -> return (f x y)
  munzip (Identity (a, b)) = (Identity a, Identity b)

instance MonadZip Solo where
  mzipWith f a b = a >>= \x -> b >>= \y -> return (f x y)
  munzip (MkSolo (a, b)) = (MkSolo a, MkSolo b)

instance MonadZip Dual where
  mzipWith f a b = a >>= \x -> b >>= \y -> return (f x y)

instance MonadZip Sum where
  mzipWith f a b = a >>= \x -> b >>= \y -> return (f x y)

instance MonadZip Product where
  mzipWith f a b = a >>= \x -> b >>= \y -> return (f x y)

instance MonadZip Maybe where
  mzipWith f a b = a >>= \x -> b >>= \y -> return (f x y)

instance MonadZip First where
  mzipWith f a b = a >>= \x -> b >>= \y -> return (f x y)

instance MonadZip Last where
  mzipWith f a b = a >>= \x -> b >>= \y -> return (f x y)

instance MonadZip Down where
  mzipWith f a b = a >>= \x -> b >>= \y -> return (f x y)

instance MonadZip f => MonadZip (Alt f) where
  mzipWith f (Alt ma) (Alt mb) = Alt (mzipWith f ma mb)

instance MonadZip Proxy where
  mzipWith _ _ _ = Proxy
