-- The `NFData` instances of Foreign.C.Types (ADR 0211), from Control.DeepSeq of deepseq
-- 1.5.0.0. A program loads this module when it loads both those types and
-- Control.DeepSeq.Internal.
module Control.DeepSeq.CTypes () where

import Control.DeepSeq.Internal (NFData (rnf), rwhnf)
import Foreign.C.Types

instance NFData CChar where rnf = rwhnf
instance NFData CSChar where rnf = rwhnf
instance NFData CUChar where rnf = rwhnf
instance NFData CShort where rnf = rwhnf
instance NFData CUShort where rnf = rwhnf
instance NFData CInt where rnf = rwhnf
instance NFData CUInt where rnf = rwhnf
instance NFData CLong where rnf = rwhnf
instance NFData CULong where rnf = rwhnf
instance NFData CPtrdiff where rnf = rwhnf
instance NFData CSize where rnf = rwhnf
instance NFData CWchar where rnf = rwhnf
instance NFData CLLong where rnf = rwhnf
instance NFData CULLong where rnf = rwhnf
instance NFData CIntPtr where rnf = rwhnf
instance NFData CUIntPtr where rnf = rwhnf
instance NFData CFloat where rnf = rwhnf
instance NFData CDouble where rnf = rwhnf
instance NFData CBool where rnf = rwhnf
