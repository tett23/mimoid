{-# LANGUAGE TypeFamilies #-}
-- The instance of `PrimMonad` for the transformer of Control.Monad.Trans.RWS.Strict (ADR 0206).
module Control.Monad.Primitive.StrictRWS () where

import Control.Monad.Primitive (PrimMonad (..))
import Control.Monad.Trans.Class (lift)
import Control.Monad.Trans.RWS.Strict (RWST)

instance (Monoid w, PrimMonad m) => PrimMonad (RWST r w s m) where
  type PrimState (RWST r w s m) = PrimState m
  primitive f = lift (primitive f)
