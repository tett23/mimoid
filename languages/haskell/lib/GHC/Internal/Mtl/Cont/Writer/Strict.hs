-- Instances of Control.Monad.Cont.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Cont.Class and Control.Monad.Trans.Writer.Strict.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Cont.Writer.Strict () where

import Control.Monad.Cont.Class
import qualified Control.Monad.Trans.Writer.Strict as StrictWriter

instance (Monoid w, MonadCont m) => MonadCont (StrictWriter.WriterT w m) where
    callCC = StrictWriter.liftCallCC callCC
