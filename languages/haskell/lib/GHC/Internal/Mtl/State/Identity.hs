-- Instances of Control.Monad.State.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.State.Class and Control.Monad.Trans.Identity.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.State.Identity () where

import Control.Monad.State.Class
import Control.Monad.Trans.Identity (IdentityT)
import Control.Monad.Trans.Class (lift)

instance MonadState s m => MonadState s (IdentityT m) where
    get = lift get
    put = lift . put
    state = lift . state
