-- Instances of Control.Monad.Cont.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Cont.Class and Control.Monad.Trans.State.Strict.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Cont.State.Strict () where

import Control.Monad.Cont.Class
import qualified Control.Monad.Trans.State.Strict as StrictState

instance MonadCont m => MonadCont (StrictState.StateT s m) where
    callCC = StrictState.liftCallCC' callCC
