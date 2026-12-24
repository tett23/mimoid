-- The `NFData` instance of Data.IntMap (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.IntMap () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.IntMap.Internal (IntMap (..))
import qualified Data.Map.Internal as M

-- containers 0.7 visits the elements of the negative keys last.
instance NFData a => NFData (IntMap a) where
  rnf (IntMap m) = rnf (go (>= 0)) `seq` rnf (go (< 0))
    where
      go p = [x | (k, x) <- M.toAscList m, p k]
