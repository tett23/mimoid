-- Text.Read (ADR 0135, ADR 0197), from base 4.20.2.0.
module Text.Read
  ( Read (..)
  , ReadS
  , reads
  , read
  , readParen
  , lex
  , module Text.ParserCombinators.ReadPrec
  , Lexeme (..)
  , lexP
  , parens
  , readListDefault
  , readListPrecDefault
  , readEither
  , readMaybe
  ) where

import GHC.Read (lex, lexP, parens, readListDefault, readListPrecDefault, readParen)
import Prelude hiding (lex, readParen)
import qualified Text.ParserCombinators.ReadP as P
import Text.ParserCombinators.ReadPrec
import Text.Read.Lex (Lexeme (..))

readEither :: Read a => String -> Either String a
readEither s =
  case [ x | (x,"") <- readPrec_to_S read' minPrec s ] of
    [x] -> Right x
    []  -> Left "Prelude.read: no parse"
    _   -> Left "Prelude.read: ambiguous parse"
 where
  read' =
    do x <- readPrec
       lift P.skipSpaces
       return x

readMaybe :: Read a => String -> Maybe a
readMaybe s = case readEither s of
                Left _  -> Nothing
                Right a -> Just a
