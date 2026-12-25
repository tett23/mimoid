-- Control.Monad.STM (ADR 0251), with the names of stm 2.5.3.1.
module Control.Monad.STM
  ( STM
  , atomically
  , retry
  , orElse
  , check
  , throwSTM
  , catchSTM
  ) where

import GHC.Internal.STM

check :: Bool -> STM ()
check b = if b then return () else retry
