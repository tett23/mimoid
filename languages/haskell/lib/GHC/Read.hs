-- GHC.Read (ADR 0197), from base 4.20.2.0.
module GHC.Read
  ( Read (..)
  , ReadS
  , lex
  , lexLitChar
  , readLitChar
  , lexDigits
  , lexP
  , expectP
  , paren
  , parens
  , list
  , choose
  , readListDefault
  , readListPrecDefault
  , readNumber
  , readField
  , readFieldHash
  , readSymField
  , readParen
  ) where

import GHC.Internal.Read
import Prelude (ReadS)
