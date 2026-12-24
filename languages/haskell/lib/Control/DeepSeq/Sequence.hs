-- The `NFData` instance of Data.Sequence (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Sequence () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.Sequence (Seq)

-- From left to right. containers 0.7 visits both ends before the middle.
instance NFData a => NFData (Seq a) where
  rnf = foldr (\x r -> rnf x `seq` r) ()
