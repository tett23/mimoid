-- String literals of other types (ADR 0049). With OverloadedStrings, a string literal
-- is `fromString` of its characters.
module Data.String (IsString (..), String, lines, unlines, unwords, words) where

class IsString a where
  fromString :: String -> a

instance IsString [Char] where
  fromString s = s
