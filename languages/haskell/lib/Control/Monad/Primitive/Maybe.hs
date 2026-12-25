{-# LANGUAGE TypeFamilies #-}
-- The instance of `PrimMonad` for the transformer of Control.Monad.Trans.Maybe (ADR 0206).
module Control.Monad.Primitive.Maybe () where

import Control.Monad.Primitive (PrimMonad (..))
import Control.Monad.Trans.Class (lift)
import Control.Monad.Trans.Maybe (MaybeT)

instance PrimMonad m => PrimMonad (MaybeT m) where
  type PrimState (MaybeT m) = PrimState m
  primitive f = lift (primitive f)
