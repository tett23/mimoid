-- The `NFData` instance of Data.IntMap (ADR 0211), from containers 0.7. A program loads
-- this module when it loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.IntMap () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.IntMap.Internal (IntMap (..))

instance NFData a => NFData (IntMap a) where
  rnf Nil = ()
  rnf (Tip _ v) = rnf v
  rnf (Bin _ _ l r) = rnf l `seq` rnf r
