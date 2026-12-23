-- The state thread monad (ADR 0049); see Control.Monad.ST.Unsafe.
module Control.Monad.ST (ST, runST, RealWorld) where

import GHC.Exts (RealWorld)
import Control.Monad.ST.Unsafe (ST, runST)
