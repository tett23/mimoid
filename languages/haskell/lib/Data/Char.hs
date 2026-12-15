-- Characters (ADR 0049).
module Data.Char (ord, chr, isDigit, isHexDigit, isSpace, isUpper, isLower, isAlpha, isAlphaNum, toUpper, toLower, digitToInt) where

ord :: Char -> Int
ord c = prim'ord c

chr :: Int -> Char
chr n = prim'chr n

isDigit :: Char -> Bool
isDigit c = c >= '0' && c <= '9'

isHexDigit :: Char -> Bool
isHexDigit c = isDigit c || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F')

isSpace :: Char -> Bool
isSpace c = c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\f' || c == '\v'

isUpper, isLower, isAlpha, isAlphaNum :: Char -> Bool
isUpper c = c >= 'A' && c <= 'Z'
isLower c = c >= 'a' && c <= 'z'
isAlpha c = isUpper c || isLower c
isAlphaNum c = isAlpha c || isDigit c

toUpper, toLower :: Char -> Char
toUpper c = if isLower c then chr (ord c - 32) else c
toLower c = if isUpper c then chr (ord c + 32) else c

digitToInt :: Char -> Int
digitToInt c
  | isDigit c = ord c - ord '0'
  | c >= 'a' && c <= 'f' = ord c - ord 'a' + 10
  | c >= 'A' && c <= 'F' = ord c - ord 'A' + 10
  | otherwise = error "Data.Char.digitToInt: not a digit"
