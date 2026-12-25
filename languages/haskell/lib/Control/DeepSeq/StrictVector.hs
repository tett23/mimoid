-- The `NFData` instances of Data.Vector.Strict (ADR 0206, ADR 0211), as those of Data.Vector.
module Control.DeepSeq.StrictVector () where

import Control.DeepSeq.Internal (NFData (..), NFData1 (..))
import Data.Vector.Strict (Vector)
import qualified Data.Vector.Strict as V

instance NFData a => NFData (Vector a) where
  rnf = liftRnf rnf

instance NFData1 Vector where
  liftRnf f = V.foldl' (\_ x -> f x) ()
