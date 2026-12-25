-- The `NFData` instances of Data.Vector.Unboxed (ADR 0206, ADR 0211). The elements are already
-- evaluated.
module Control.DeepSeq.UnboxedVector () where

import Control.DeepSeq.Internal (NFData (..), NFData1 (..))
import Data.Vector.Internal.Unboxed (MVector, Vector)

instance NFData (Vector a) where
  rnf v = v `seq` ()

instance NFData (MVector s a) where
  rnf m = m `seq` ()

instance NFData1 Vector where
  liftRnf _ v = v `seq` ()

instance NFData1 (MVector s) where
  liftRnf _ m = m `seq` ()
