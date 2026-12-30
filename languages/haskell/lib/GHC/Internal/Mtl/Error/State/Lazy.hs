-- Instances of Control.Monad.Error.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Error.Class and Control.Monad.Trans.State.Lazy.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Error.State.Lazy () where

import Control.Monad.Error.Class
import qualified Control.Monad.Trans.State.Lazy as LazyState
import Control.Monad.Trans.Class (lift)

instance MonadError e m => MonadError e (LazyState.StateT s m) where
    throwError = lift . throwError
    catchError = LazyState.liftCatch catchError
