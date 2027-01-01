-- Instances of Control.Monad.Reader.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Reader.Class and Control.Monad.Trans.Identity.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Reader.Identity () where

import Control.Monad.Reader.Class
import Control.Monad.Trans.Identity (IdentityT, mapIdentityT)
import Control.Monad.Trans.Class (lift)

instance MonadReader r m => MonadReader r (IdentityT m) where
    ask   = lift ask
    local = mapIdentityT . local
    reader = lift . reader
