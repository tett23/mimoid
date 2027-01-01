-- Instances of Control.Monad.Error.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Error.Class and Control.Monad.Trans.RWS.Strict.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Error.RWS.Strict () where

import Control.Monad.Error.Class
import qualified Control.Monad.Trans.RWS.Strict as StrictRWS
import Control.Monad.Trans.Class (lift)
import Data.Monoid (Monoid)

instance (Monoid w, MonadError e m) => MonadError e (StrictRWS.RWST r w s m) where
    throwError = lift . throwError
    catchError = StrictRWS.liftCatch catchError
