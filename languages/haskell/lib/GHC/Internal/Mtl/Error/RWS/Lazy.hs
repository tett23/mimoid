-- Instances of Control.Monad.Error.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Error.Class and Control.Monad.Trans.RWS.Lazy.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Error.RWS.Lazy () where

import Control.Monad.Error.Class
import qualified Control.Monad.Trans.RWS.Lazy as LazyRWS
import Control.Monad.Trans.Class (lift)
import Data.Monoid (Monoid)

instance (Monoid w, MonadError e m) => MonadError e (LazyRWS.RWST r w s m) where
    throwError = lift . throwError
    catchError = LazyRWS.liftCatch catchError
