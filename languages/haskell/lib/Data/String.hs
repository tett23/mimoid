-- String literals of other types (ADR 0049). With OverloadedStrings, a string literal
-- is `fromString` of its characters.
module Data.String (IsString (..), String, lines, unlines, unwords, words) where

import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))

class IsString a where
  fromString :: String -> a

instance IsString [Char] where
  fromString s = s

instance IsString a => IsString (Const a b) where
  fromString s = Const (fromString s)

instance IsString a => IsString (Identity a) where
  fromString s = Identity (fromString s)
