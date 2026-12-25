{-# LANGUAGE TypeFamilies #-}
-- The instance of `PrimMonad` for the transformer of Control.Monad.Trans.Reader (ADR 0206).
module Control.Monad.Primitive.Reader () where

import Control.Monad.Primitive (PrimMonad (..))
import Control.Monad.Trans.Class (lift)
import Control.Monad.Trans.Reader (ReaderT)

instance PrimMonad m => PrimMonad (ReaderT r m) where
  type PrimState (ReaderT r m) = PrimState m
  primitive f = lift (primitive f)
