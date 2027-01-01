-- Control.Monad.STM (root ADR 0251).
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
