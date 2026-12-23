-- The `NFData` instance of Data.ByteString (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.ByteString () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.ByteString.Internal (ByteString)

instance NFData ByteString where rnf x = seq x ()
