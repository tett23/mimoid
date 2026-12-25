-- The `NFData` instances of Data.Fixed (ADR 0211, ADR 0202), from deepseq 1.5.0.0. A program loads
-- this module when it loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Fixed () where

import Control.DeepSeq.Internal (NFData (..), NFData1 (..), rwhnf)
import Data.Fixed (Fixed)

instance NFData (Fixed a) where rnf = rwhnf

instance NFData1 Fixed where liftRnf _ = rwhnf
