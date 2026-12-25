-- The instances of Read for the types of System.Directory (ADR 0212), as GHC derives them.
module GHC.Internal.Read.Directory () where

import GHC.Internal.Path (Permissions (..), XdgDirectory (..), XdgDirectoryList (..))
import GHC.Internal.Read
import Prelude

instance Read Permissions where
  readPrec = parens (prec 11 (do
    expectP (Ident "Permissions")
    r <- flag "{" "readable"
    w <- flag "," "writable"
    e <- flag "," "executable"
    s <- flag "," "searchable"
    expectP (Punc "}")
    return (Permissions r w e s)))
    where
      flag before name = expectP (Punc before) >> readField name (reset readPrec)
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read XdgDirectory where
  readPrec = parens (choose [(show d, return d) | d <- [minBound .. maxBound]])
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read XdgDirectoryList where
  readPrec = parens (choose [(show d, return d) | d <- [minBound .. maxBound]])
  readListPrec = readListPrecDefault
  readList = readListDefault
