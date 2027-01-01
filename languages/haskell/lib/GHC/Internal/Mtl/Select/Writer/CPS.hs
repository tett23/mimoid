-- Instances of Control.Monad.Select, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Select and Control.Monad.Trans.Writer.CPS.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Select.Writer.CPS () where

import Control.Monad.Select
import Control.Monad.Trans.Class (MonadTrans (lift))
import qualified Control.Monad.Trans.Writer.CPS as CPSWriter

instance (MonadSelect w' m) => MonadSelect w' (CPSWriter.WriterT w m) where
  select = lift . select
