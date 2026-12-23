-- The `NFData` instance of Data.Map (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Map () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.Map.Internal (Map (..))

instance (NFData k, NFData a) => NFData (Map k a) where
  rnf Tip = ()
  rnf (Bin _ kx x l r) = rnf kx `seq` rnf x `seq` rnf l `seq` rnf r
