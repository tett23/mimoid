-- Instances of Control.Monad.Cont.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Cont.Class and Control.Monad.Trans.Maybe.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Cont.Maybe () where

import Control.Monad.Cont.Class
import Control.Monad.Trans.Maybe (MaybeT)
import qualified Control.Monad.Trans.Maybe as Maybe

instance MonadCont m => MonadCont (MaybeT m) where
    callCC = Maybe.liftCallCC callCC
