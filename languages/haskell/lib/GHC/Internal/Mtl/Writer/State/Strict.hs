-- Instances of Control.Monad.Writer.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Writer.Class and Control.Monad.Trans.State.Strict.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Writer.State.Strict () where

import Control.Monad.Writer.Class
import qualified Control.Monad.Trans.State.Strict as Strict
import Control.Monad.Trans.Class (lift)

instance MonadWriter w m => MonadWriter w (Strict.StateT s m) where
    writer = lift . writer
    tell   = lift . tell
    listen = Strict.liftListen listen
    pass   = Strict.liftPass pass
