-- The instance of Read for the type of Data.ByteString.Short (ADR 0197).
module GHC.Internal.Read.ShortByteString () where

import Data.ByteString.Short (ShortByteString, toShort)
import GHC.Internal.Read.ByteString ()
import GHC.Internal.Read
import Prelude

instance Read ShortByteString where
  readsPrec d s = [(toShort x, rest) | (x, rest) <- readsPrec d s]
