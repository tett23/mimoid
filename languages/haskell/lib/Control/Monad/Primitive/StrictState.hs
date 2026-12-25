{-# LANGUAGE TypeFamilies #-}
-- The instance of `PrimMonad` for the transformer of Control.Monad.Trans.State.Strict (ADR 0206).
module Control.Monad.Primitive.StrictState () where

import Control.Monad.Primitive (PrimMonad (..))
import Control.Monad.Trans.Class (lift)
import Control.Monad.Trans.State.Strict (StateT)

instance PrimMonad m => PrimMonad (StateT s m) where
  type PrimState (StateT s m) = PrimState m
  primitive f = lift (primitive f)
