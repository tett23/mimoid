-- The `NFData` instance of Data.IntSet (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.IntSet () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.IntSet.Internal (IntSet)

instance NFData IntSet where rnf x = seq x ()
