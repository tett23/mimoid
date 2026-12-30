-- Instances of Control.Monad.Reader.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Reader.Class and Control.Monad.Trans.Select.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Reader.Select () where

import Control.Monad.Reader.Class
import Control.Monad.Trans.Select (SelectT (SelectT), runSelectT)
import Control.Monad.Trans.Class (lift)

instance
  ( MonadReader r' m
  ) => MonadReader r' (SelectT r m) where
    ask = lift ask
    local f m = SelectT $ \c -> do
      r <- ask
      local f (runSelectT m (local (const r) . c))
    reader = lift . reader
