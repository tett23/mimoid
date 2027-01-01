-- Instances of Control.Monad.Reader.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Reader.Class and Control.Monad.Trans.Writer.CPS.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Reader.Writer.CPS () where

import Control.Monad.Reader.Class
import qualified Control.Monad.Trans.Writer.CPS as CPS
import Control.Monad.Trans.Class (lift)

instance (Monoid w, MonadReader r m) => MonadReader r (CPS.WriterT w m) where
    ask   = lift ask
    local = CPS.mapWriterT . local
    reader = lift . reader
