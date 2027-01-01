-- Instances of Control.Monad.Reader.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Reader.Class and Control.Monad.Trans.Except.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Reader.Except () where

import Control.Monad.Reader.Class
import Control.Monad.Trans.Except (ExceptT, mapExceptT)
import Control.Monad.Trans.Class (lift)

instance MonadReader r m => MonadReader r (ExceptT e m) where
    ask   = lift ask
    local = mapExceptT . local
    reader = lift . reader
