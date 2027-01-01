-- Instances of Control.Monad.Writer.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Writer.Class and Control.Monad.Trans.Reader.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Writer.Reader () where

import Control.Monad.Writer.Class
import Control.Monad.Trans.Reader (ReaderT, mapReaderT)
import Control.Monad.Trans.Class (lift)

instance MonadWriter w m => MonadWriter w (ReaderT r m) where
    writer = lift . writer
    tell   = lift . tell
    listen = mapReaderT listen
    pass   = mapReaderT pass
