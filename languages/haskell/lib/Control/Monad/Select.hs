-- Made from Control/Monad/Select.hs of mtl 2.3.1 by
-- scripts/import-mtl.sh and scripts/mtl.patch (ADR 0211). Do not edit.
--
-- Copyright: (C) Koz Ross 2022
-- License     :  BSD-style (see NOTICE)
{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE FunctionalDependencies #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE Trustworthy #-}
{-# LANGUAGE UndecidableInstances #-}
{-# OPTIONS_GHC -Wno-trustworthy-safe #-}

module Control.Monad.Select
  (
    MonadSelect (..),

    LiftingSelect (..),
  )
where

import Control.Monad.Trans.Class (MonadTrans (lift))
import Control.Monad.Trans.Select (SelectT)
import qualified Control.Monad.Trans.Select as Select
import Data.Functor.Identity (Identity)
import Data.Kind (Type)

class (Monad m) => MonadSelect r m | m -> r where
  select :: ((a -> r) -> a) -> m a

instance MonadSelect r (SelectT r Identity) where
  select = Select.select

newtype LiftingSelect (t :: (Type -> Type) -> Type -> Type) (m :: Type -> Type) (a :: Type)
  = LiftingSelect (t m a)

instance Functor (t m) => Functor (LiftingSelect t m) where
  fmap f (LiftingSelect x) = LiftingSelect (fmap f x)

instance Applicative (t m) => Applicative (LiftingSelect t m) where
  pure = LiftingSelect . pure
  LiftingSelect f <*> LiftingSelect x = LiftingSelect (f <*> x)
  LiftingSelect x *> LiftingSelect y = LiftingSelect (x *> y)

instance Monad (t m) => Monad (LiftingSelect t m) where
  LiftingSelect x >>= f = LiftingSelect (x >>= \y -> case f y of LiftingSelect z -> z)

instance (MonadTrans t, MonadSelect r m, Monad (t m)) => MonadSelect r (LiftingSelect t m) where
  select f = LiftingSelect . lift $ select f
