-- Instances of Control.Monad.Cont.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Cont.Class and Control.Monad.Trans.RWS.Lazy.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Cont.RWS.Lazy () where

import Control.Monad.Cont.Class
import qualified Control.Monad.Trans.RWS.Lazy as LazyRWS

instance (Monoid w, MonadCont m) => MonadCont (LazyRWS.RWST r w s m) where
    callCC = LazyRWS.liftCallCC' callCC
