-- Instances of Control.Monad.State.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.State.Class and Control.Monad.Trans.Writer.Lazy.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.State.Writer.Lazy () where

import Control.Monad.State.Class
import qualified Control.Monad.Trans.Writer.Lazy as Lazy
import Control.Monad.Trans.Class (lift)

instance (Monoid w, MonadState s m) => MonadState s (Lazy.WriterT w m) where
    get = lift get
    put = lift . put
    state = lift . state
