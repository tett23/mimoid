-- Instances of Control.Monad.Writer.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Writer.Class and Control.Monad.Trans.RWS.Strict.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Writer.RWS.Strict () where

import Control.Monad.Writer.Class
import qualified Control.Monad.Trans.RWS.Strict as StrictRWS

instance (Monoid w, Monad m) => MonadWriter w (StrictRWS.RWST r w s m) where
    writer = StrictRWS.writer
    tell   = StrictRWS.tell
    listen = StrictRWS.listen
    pass   = StrictRWS.pass
