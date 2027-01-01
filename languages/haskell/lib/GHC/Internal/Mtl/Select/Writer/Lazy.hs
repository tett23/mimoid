-- Instances of Control.Monad.Select, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Select and Control.Monad.Trans.Writer.Lazy.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Select.Writer.Lazy () where

import Control.Monad.Select
import Control.Monad.Trans.Class (MonadTrans (lift))
import qualified Control.Monad.Trans.Writer.Lazy as LazyWriter

instance (MonadSelect w' m, Monoid w) => MonadSelect w' (LazyWriter.WriterT w m) where
  select = lift . select
