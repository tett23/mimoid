-- Instances of Control.Monad.Reader.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Reader.Class and Control.Monad.Trans.Accum.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Reader.Accum () where

import Control.Monad.Reader.Class
import Control.Monad.Trans.Accum (AccumT)
import qualified Control.Monad.Trans.Accum as Accum
import Control.Monad.Trans.Class (lift)

instance
  ( Monoid w
  , MonadReader r m
  ) => MonadReader r (AccumT w m) where
    ask = lift ask
    local = Accum.mapAccumT . local
    reader = lift . reader
