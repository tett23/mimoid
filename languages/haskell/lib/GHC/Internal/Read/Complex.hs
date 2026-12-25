-- The instance of Read for Data.Complex (ADR 0217).
module GHC.Internal.Read.Complex () where

import Data.Complex (Complex (..))
import GHC.Internal.Read
import Prelude
import qualified Text.Read.Lex as L

instance Read a => Read (Complex a) where
  readPrec = parens (prec 6 (do
    x <- step readPrec
    expectP (L.Symbol ":+")
    y <- step readPrec
    return (x :+ y)))
  readListPrec = readListPrecDefault
  readList = readListDefault
