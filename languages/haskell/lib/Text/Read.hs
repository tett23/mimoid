-- Safe parsing via Read (ADR 0135).
module Text.Read
  ( Read (..)
  , read
  , reads
  , readMaybe
  , readEither
  ) where

import Prelude
import Data.Char (isSpace)

readEither :: Read a => String -> Either String a
readEither s =
  case [x | (x, rest) <- reads s, all isSpace rest] of
    [x] -> Right x
    [] -> Left "Prelude.read: no parse"
    _ -> Left "Prelude.read: ambiguous parse"

readMaybe :: Read a => String -> Maybe a
readMaybe s = case readEither s of
  Left _ -> Nothing
  Right x -> Just x
