-- The `NFData` instance of Data.Complex (ADR 0211, ADR 0217), from deepseq 1.5.0.0. A program loads
-- this module when it loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Complex () where

import Control.DeepSeq.Internal (NFData (..))
import Data.Complex (Complex (..))

instance (NFData a) => NFData (Complex a) where
  rnf (x :+ y) = rnf x `seq` rnf y `seq` ()
