-- Instances of Control.Monad.RWS.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.RWS.Class and Control.Monad.Trans.Except.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.RWS.Except () where

import Control.Monad.RWS.Class
import Control.Monad.Reader.Class
import Control.Monad.State.Class
import Control.Monad.Writer.Class
import Control.Monad.Trans.Except (ExceptT)

instance MonadRWS r w s m => MonadRWS r w s (ExceptT e m)
