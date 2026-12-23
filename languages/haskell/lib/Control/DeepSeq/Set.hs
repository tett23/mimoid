-- The `NFData` instance of Data.Set (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Set () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.Set.Internal (Set (..))

instance NFData a => NFData (Set a) where
  rnf Tip = ()
  rnf (Bin _ y l r) = rnf y `seq` rnf l `seq` rnf r
