-- The `NFData` instance of Data.ByteString.Lazy (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.LazyByteString () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.ByteString.Lazy (ByteString, toStrict)

instance NFData ByteString where rnf x = seq (toStrict x) ()
