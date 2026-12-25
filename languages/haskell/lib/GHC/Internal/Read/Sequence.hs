-- The instances of Read for the types of Data.Sequence (ADR 0199), from containers 0.7.
module GHC.Internal.Read.Sequence () where

import Data.Functor.Classes (Read1 (..))
import Data.Sequence.Internal (Seq, ViewL (..), ViewR (..), fromList)
import GHC.Internal.Read
import Prelude

instance Read a => Read (Seq a) where
  readPrec = parens (prec 10 (do
    expectP (Ident "fromList")
    xs <- readPrec
    return (fromList xs)))
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read1 Seq where
  liftReadsPrec _rp readLst p = readParen (p > 10) $ \r -> do
    ("fromList",s) <- lex r
    (xs,t) <- readLst s
    pure (fromList xs, t)

deriving instance Read a => Read (ViewL a)
deriving instance Read a => Read (ViewR a)
