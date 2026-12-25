-- Control.Monad.Fix (ADR 0197), from ghc-internal 9.1003.0.
module Control.Monad.Fix
  ( MonadFix (mfix)
  , fix
  ) where

import Control.Monad.ST (ST, fixST)
import Data.Function (fix)
import Data.Functor.Identity (Identity (..))
import Data.Monoid (Alt (..), Ap (..), Dual (..), First (..), Last (..), Product (..), Sum (..))
import Data.Ord (Down (..))
import qualified Data.Semigroup as S
import Data.Tuple (Solo (..), getSolo)
import System.IO (fixIO)

class Monad m => MonadFix m where
  mfix :: (a -> m a) -> m a

instance MonadFix Solo where
  mfix f = let a = f (getSolo a) in a

instance MonadFix Maybe where
  mfix f = let a = f (unJust a) in a
    where
      unJust (Just x) = x
      unJust Nothing = errorWithoutStackTrace "mfix Maybe: Nothing"

instance MonadFix [] where
  mfix f = case fix (f . head) of
    [] -> []
    (x : _) -> x : mfix (drop 1 . f)

instance MonadFix NonEmpty where
  mfix f = case fix (f . neHead) of
    ~(x :| _) -> x :| mfix (neTail . f)
   where
    neHead ~(a :| _) = a
    neTail ~(_ :| as) = as

instance MonadFix IO where
  mfix = fixIO

instance MonadFix (ST s) where
  mfix = fixST

instance MonadFix ((->) r) where
  mfix f = \r -> let a = f a r in a

instance MonadFix (Either e) where
  mfix f = let a = f (unRight a) in a
    where
      unRight (Right x) = x
      unRight (Left _) = errorWithoutStackTrace "mfix Either: Left"

instance MonadFix Identity where
  mfix f = Identity (fix (runIdentity . f))

instance MonadFix Down where
  mfix f = Down (fix (getDown . f))

instance MonadFix Dual where
  mfix f = Dual (fix (getDual . f))

instance MonadFix Sum where
  mfix f = Sum (fix (getSum . f))

instance MonadFix Product where
  mfix f = Product (fix (getProduct . f))

instance MonadFix S.Min where
  mfix f = S.Min (fix (S.getMin . f))

instance MonadFix S.Max where
  mfix f = S.Max (fix (S.getMax . f))

instance MonadFix S.First where
  mfix f = S.First (fix (S.getFirst . f))

instance MonadFix S.Last where
  mfix f = S.Last (fix (S.getLast . f))

instance MonadFix First where
  mfix f = First (mfix (getFirst . f))

instance MonadFix Last where
  mfix f = Last (mfix (getLast . f))

instance MonadFix f => MonadFix (Alt f) where
  mfix f = Alt (mfix (getAlt . f))

instance MonadFix f => MonadFix (Ap f) where
  mfix f = Ap (mfix (getAp . f))
