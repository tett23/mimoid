{-# LANGUAGE TypeFamilies #-}
-- The instance of `PrimMonad` for the transformer of Control.Monad.Trans.Identity (ADR 0206).
module Control.Monad.Primitive.Identity () where

import Control.Monad.Primitive (PrimMonad (..), PrimBase (..))
import Control.Monad.Trans.Class (lift)
import Control.Monad.Trans.Identity (IdentityT (..))

instance PrimMonad m => PrimMonad (IdentityT m) where
  type PrimState (IdentityT m) = PrimState m
  primitive f = lift (primitive f)

instance PrimBase m => PrimBase (IdentityT m) where
  internal (IdentityT m) = internal m
