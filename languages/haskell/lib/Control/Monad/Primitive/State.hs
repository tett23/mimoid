{-# LANGUAGE TypeFamilies #-}
-- The instance of `PrimMonad` for the transformer of Control.Monad.Trans.State.Lazy (ADR 0206).
module Control.Monad.Primitive.State () where

import Control.Monad.Primitive (PrimMonad (..))
import Control.Monad.Trans.Class (lift)
import Control.Monad.Trans.State.Lazy (StateT)

instance PrimMonad m => PrimMonad (StateT s m) where
  type PrimState (StateT s m) = PrimState m
  primitive f = lift (primitive f)
