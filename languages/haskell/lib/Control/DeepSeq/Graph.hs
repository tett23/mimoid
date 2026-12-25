-- The `NFData` instance of Data.Graph (ADR 0211), from containers 0.7. A program loads
-- this module when it loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Graph () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.Graph (SCC (..))
import Data.List.NonEmpty (NonEmpty (..))

instance NFData a => NFData (SCC a) where
  rnf (AcyclicSCC v) = rnf v
  rnf (NECyclicSCC (v :| vs)) = rnf v `seq` rnf vs
