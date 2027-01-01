-- Instances of Control.Monad.Writer.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Writer.Class and Control.Monad.Trans.Except.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Writer.Except () where

import Control.Monad.Writer.Class
import Control.Monad.Trans.Except (ExceptT)
import qualified Control.Monad.Trans.Except as Except
import Control.Monad.Trans.Class (lift)

instance MonadWriter w m => MonadWriter w (ExceptT e m) where
    writer = lift . writer
    tell   = lift . tell
    listen = Except.liftListen listen
    pass   = Except.liftPass pass
