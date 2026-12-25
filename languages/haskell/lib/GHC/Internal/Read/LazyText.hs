-- The instance of Read for the type of Data.Text.Lazy (ADR 0197).
module GHC.Internal.Read.LazyText () where

import Data.Text.Lazy (Text, pack)
import GHC.Internal.Read
import Prelude

instance Read Text where
  readsPrec d s = [(pack x, rest) | (x, rest) <- readsPrec d s]
