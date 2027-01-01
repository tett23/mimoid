-- Instances of Control.Monad.Cont.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Cont.Class and Control.Monad.Trans.Writer.CPS.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Cont.Writer.CPS () where

import Control.Monad.Cont.Class
import qualified Control.Monad.Trans.Writer.CPS as CPSWriter

instance (Monoid w, MonadCont m) => MonadCont (CPSWriter.WriterT w m) where
    callCC = CPSWriter.liftCallCC callCC
