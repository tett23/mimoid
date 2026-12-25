-- The `NFData` instances of Data.Vector (ADR 0206, ADR 0211). A program loads this module when it
-- loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Vector () where

import Control.DeepSeq.Internal (NFData (..), NFData1 (..))
import Data.Vector (Vector)
import qualified Data.Vector as V

instance NFData a => NFData (Vector a) where
  rnf = liftRnf rnf

instance NFData1 Vector where
  liftRnf f = V.foldl' (\_ x -> f x) ()
