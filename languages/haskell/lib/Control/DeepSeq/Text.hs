-- The `NFData` instance of Data.Text (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Text () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.Text.Internal (Text)

instance NFData Text where rnf x = seq x ()
