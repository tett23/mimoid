-- The instance of Binary for Data.Tree (ADR 0207), from binary 0.8.9.3. A program loads this
-- module only when it uses both.
module Data.Binary.Tree () where

import Control.Monad (liftM2)
import Data.Binary.Class (Binary (..))
import Data.Tree (Tree (..))

instance Binary e => Binary (Tree e) where
  put (Node r s) = put r <> put s
  get = liftM2 Node get get
