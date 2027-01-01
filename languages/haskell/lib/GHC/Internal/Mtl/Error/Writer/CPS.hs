-- Instances of Control.Monad.Error.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Error.Class and Control.Monad.Trans.Writer.CPS.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Error.Writer.CPS () where

import Control.Monad.Error.Class
import qualified Control.Monad.Trans.Writer.CPS as CPSWriter
import Control.Monad.Trans.Class (lift)
import Data.Monoid (Monoid)

instance (Monoid w, MonadError e m) => MonadError e (CPSWriter.WriterT w m) where
    throwError = lift . throwError
    catchError = CPSWriter.liftCatch catchError
