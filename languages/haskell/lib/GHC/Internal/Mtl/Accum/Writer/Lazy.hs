-- Instances of Control.Monad.Accum, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Accum and Control.Monad.Trans.Writer.Lazy.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Accum.Writer.Lazy () where

import Control.Monad.Accum
import Control.Monad.Trans.Class (MonadTrans (lift))
import qualified Control.Monad.Trans.Writer.Lazy as LazyWriter

instance (MonadAccum w' m, Monoid w) => MonadAccum w' (LazyWriter.WriterT w m) where
  look = lift look
  add = lift . add
  accum = lift . accum
