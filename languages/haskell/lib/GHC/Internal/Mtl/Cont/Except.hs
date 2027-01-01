-- Instances of Control.Monad.Cont.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Cont.Class and Control.Monad.Trans.Except.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Cont.Except () where

import Control.Monad.Cont.Class
import Control.Monad.Trans.Except (ExceptT)
import qualified Control.Monad.Trans.Except as Except

instance MonadCont m => MonadCont (ExceptT e m) where
    callCC = Except.liftCallCC callCC
