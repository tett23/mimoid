-- The `NFData` instance of Data.Tree (ADR 0211), from containers 0.7. A program loads
-- this module when it loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Tree () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.Tree (Tree (..))

instance NFData a => NFData (Tree a) where
  rnf (Node x ts) = rnf x `seq` rnf ts
