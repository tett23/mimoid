-- The instance of Read for the type of Data.ByteString.Lazy (ADR 0197).
module GHC.Internal.Read.LazyByteString () where

import Data.ByteString.Lazy.Internal (ByteString, packChars)
import GHC.Internal.Read
import Prelude

instance Read ByteString where
  readsPrec d s = [(packChars x, rest) | (x, rest) <- readsPrec d s]
