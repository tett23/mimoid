-- Made from Control/Monad/Cont/Class.hs of mtl 2.3.1 by
-- scripts/import-mtl.sh and scripts/mtl.patch (ADR 0211). Do not edit.
--
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE Safe #-}
{-# LANGUAGE PolyKinds #-}
{-# OPTIONS_GHC -Wno-redundant-constraints #-}

module Control.Monad.Cont.Class (
    MonadCont(..),
    label,
    label_,
    liftCallCC,
  ) where

import Data.Kind (Type)
import Control.Monad.Fix (fix)
import Control.Monad.Trans.Cont (ContT)
import qualified Control.Monad.Trans.Cont as ContT
import Control.Monad.Trans.Class (MonadTrans (lift))
import Control.Monad.Signatures (CallCC)
import Control.Monad (join)

class Monad m => MonadCont (m :: Type -> Type) where
    callCC :: ((a -> m b) -> m a) -> m a
    {-# MINIMAL callCC #-}

instance MonadCont (ContT r m) where
    callCC = ContT.callCC

label :: MonadCont m  => a -> m (a -> m b, a)
label a = callCC $ \k -> let go b = k (go, b) in return (go, a)

label_ :: MonadCont m => m (m a)
label_ = callCC $ return . fix

liftCallCC ::
  forall (t :: (Type -> Type) -> Type -> Type) (m :: Type -> Type) (a :: Type) (b :: Type) .
  (MonadTrans t, Monad m, Monad (t m)) =>
  CallCC m (t m a) b -> CallCC (t m) a b
liftCallCC f g = join . lift . f $ \exit -> pure $ g (lift . exit . pure)
