-- The `NFData` instance of Data.Graph (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Graph () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.Graph (SCC (..))

instance NFData a => NFData (SCC a) where
  rnf (AcyclicSCC v) = rnf v
  rnf (CyclicSCC vs) = rnf vs
