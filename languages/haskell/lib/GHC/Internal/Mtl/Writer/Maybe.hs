-- Instances of Control.Monad.Writer.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Writer.Class and Control.Monad.Trans.Maybe.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Writer.Maybe () where

import Control.Monad.Writer.Class
import Control.Monad.Trans.Maybe (MaybeT)
import qualified Control.Monad.Trans.Maybe as Maybe
import Control.Monad.Trans.Class (lift)

instance MonadWriter w m => MonadWriter w (MaybeT m) where
    writer = lift . writer
    tell   = lift . tell
    listen = Maybe.liftListen listen
    pass   = Maybe.liftPass pass
