-- The instance of Read for the type of Data.ByteString (ADR 0197).
module GHC.Internal.Read.ByteString () where

import Data.ByteString.Internal (ByteString, packChars)
import GHC.Internal.Read
import Prelude

instance Read ByteString where
  readsPrec d s = [(packChars x, rest) | (x, rest) <- readsPrec d s]
