-- The instance of Read for the type of Control.Applicative (ADR 0214).
module GHC.Internal.Read.Applicative () where

import Control.Applicative (ZipList (..))
import GHC.Internal.Read
import Prelude

instance Read a => Read (ZipList a) where
  readPrec = readRecord "ZipList" "getZipList" ZipList
  readListPrec = readListPrecDefault
  readList = readListDefault
