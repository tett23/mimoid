-- Instances of Control.Monad.Error.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Error.Class and Control.Monad.Trans.Accum.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Error.Accum () where

import Control.Monad.Error.Class
import Control.Monad.Trans.Accum (AccumT)
import qualified Control.Monad.Trans.Accum as Accum
import Control.Monad.Trans.Class (lift)
import Data.Monoid (Monoid)

instance
  ( Monoid w
  , MonadError e m
  ) => MonadError e (AccumT w m) where
    throwError = lift . throwError
    catchError = Accum.liftCatch catchError
