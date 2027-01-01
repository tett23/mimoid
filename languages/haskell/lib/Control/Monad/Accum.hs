-- Made from Control/Monad/Accum.hs of mtl 2.3.1 by
-- scripts/import-mtl.sh and scripts/mtl.patch (ADR 0211). Do not edit.
--
-- Copyright: (C) Koz Ross 2022, Manuel Bärenz 2021
-- License     :  BSD-style (see NOTICE)
{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE FunctionalDependencies #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE ScopedTypeVariables #-}
{-# LANGUAGE Trustworthy #-}
{-# LANGUAGE TupleSections #-}
{-# LANGUAGE UndecidableInstances #-}
{-# OPTIONS_GHC -Wno-trustworthy-safe #-}

module Control.Monad.Accum
  (
    MonadAccum (..),

    LiftingAccum (..),

    looks,
  )
where

import Control.Monad.Trans.Accum (AccumT)
import qualified Control.Monad.Trans.Accum as Accum
import Control.Monad.Trans.Class (MonadTrans (lift))
import Data.Functor (($>))
import Data.Functor.Identity (Identity)
import Data.Kind (Type)

class (Monoid w, Monad m) => MonadAccum w m | m -> w where
  look :: m w
  look = accum (,mempty)

  add :: w -> m ()
  add x = accum $ const ((), x)

  accum :: (w -> (a, w)) -> m a
  accum f = look >>= \acc -> let (res, v) = f acc in add v $> res

  {-# MINIMAL accum | look, add #-}

instance (Monoid w) => MonadAccum w (AccumT w Identity) where
  look = Accum.look
  add = Accum.add
  accum = Accum.accum

newtype LiftingAccum (t :: (Type -> Type) -> Type -> Type) (m :: Type -> Type) (a :: Type)
  = LiftingAccum (t m a)

instance Functor (t m) => Functor (LiftingAccum t m) where
  fmap f (LiftingAccum x) = LiftingAccum (fmap f x)

instance Applicative (t m) => Applicative (LiftingAccum t m) where
  pure = LiftingAccum . pure
  LiftingAccum f <*> LiftingAccum x = LiftingAccum (f <*> x)
  LiftingAccum x *> LiftingAccum y = LiftingAccum (x *> y)

instance Monad (t m) => Monad (LiftingAccum t m) where
  LiftingAccum x >>= f = LiftingAccum (x >>= \y -> case f y of LiftingAccum z -> z)

instance (MonadTrans t, Monad (t m), MonadAccum w m) => MonadAccum w (LiftingAccum t m) where
  look = LiftingAccum . lift $ look
  add x = LiftingAccum . lift $ add x
  accum f = LiftingAccum . lift $ accum f

looks ::
  forall (a :: Type) (m :: Type -> Type) (w :: Type).
  (MonadAccum w m) =>
  (w -> a) ->
  m a
looks f = f <$> look
