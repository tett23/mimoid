-- The `NFData` instance of Data.Text.Lazy (ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.LazyText () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.Text.Internal.Lazy (Text, foldrChunks)

instance NFData Text where rnf = foldrChunks (\_ rest -> rest) ()
