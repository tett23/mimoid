-- The instance of Read for Data.Version (ADR 0215).
module GHC.Internal.Read.Version () where

import Data.Version (Version (..))
import GHC.Internal.Read
import Prelude
import qualified Text.Read.Lex as L

instance Read Version where
  readPrec = parens (prec 11 (do
    expectP (L.Ident "Version")
    expectP (L.Punc "{")
    branch <- readField "versionBranch" (reset readPrec)
    expectP (L.Punc ",")
    tags <- readField "versionTags" (reset readPrec)
    expectP (L.Punc "}")
    return (Version branch tags)))
  readListPrec = readListPrecDefault
  readList = readListDefault
