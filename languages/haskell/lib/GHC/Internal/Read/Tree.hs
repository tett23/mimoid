-- The instances of Read for the type of Data.Tree (ADR 0199), from containers 0.7.
module GHC.Internal.Read.Tree () where

import Data.Functor.Classes (Read1 (..))
import Data.Tree (Tree (..))
import GHC.Internal.Read
import Prelude

deriving instance Read a => Read (Tree a)

instance Read1 Tree where
  liftReadsPrec rd rdl p = readParen (p > 10) $
    \s -> do
      ("Node", s1) <- lex s
      ("{", s2) <- lex s1
      ("rootLabel", s3) <- lex s2
      ("=", s4) <- lex s3
      (a, s5) <- rd 0 s4
      (",", s6) <- lex s5
      ("subForest", s7) <- lex s6
      ("=", s8) <- lex s7
      (fr, s9) <- liftReadList rd rdl s8
      ("}", s10) <- lex s9
      pure (Node a fr, s10)
