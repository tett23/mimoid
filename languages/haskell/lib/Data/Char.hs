-- Characters (ADR 0049, ADR 0069, ADR 0197).
module Data.Char
  ( ord
  , chr
  , isControl
  , isSpace
  , isLower
  , isLowerCase
  , isUpper
  , isUpperCase
  , isAlpha
  , isAlphaNum
  , isPrint
  , isDigit
  , isOctDigit
  , isHexDigit
  , isLetter
  , isMark
  , isNumber
  , isPunctuation
  , isSymbol
  , isSeparator
  , isAscii
  , isLatin1
  , isAsciiUpper
  , isAsciiLower
  , toUpper
  , toLower
  , toTitle
  , digitToInt
  , intToDigit
  , GeneralCategory (..)
  , generalCategory
  , showLitChar
  , lexLitChar
  , readLitChar
  , Char
  ) where

import GHC.Unicode.Tables

data GeneralCategory
  = UppercaseLetter
  | LowercaseLetter
  | TitlecaseLetter
  | ModifierLetter
  | OtherLetter
  | NonSpacingMark
  | SpacingCombiningMark
  | EnclosingMark
  | DecimalNumber
  | LetterNumber
  | OtherNumber
  | ConnectorPunctuation
  | DashPunctuation
  | OpenPunctuation
  | ClosePunctuation
  | InitialQuote
  | FinalQuote
  | OtherPunctuation
  | MathSymbol
  | CurrencySymbol
  | ModifierSymbol
  | OtherSymbol
  | Space
  | LineSeparator
  | ParagraphSeparator
  | Control
  | Format
  | Surrogate
  | PrivateUse
  | NotAssigned
  deriving (Eq, Ord, Show, Enum, Bounded)

ord :: Char -> Int
ord c = prim'ord c

chr :: Int -> Char
chr = toEnum

isDigit :: Char -> Bool
isDigit c = c >= '0' && c <= '9'

isOctDigit :: Char -> Bool
isOctDigit c = c >= '0' && c <= '7'

isHexDigit :: Char -> Bool
isHexDigit c = isDigit c || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F')

-- The 22 spaces, without the table.
isSpace :: Char -> Bool
isSpace = isSpaceChar

isAscii, isLatin1, isAsciiUpper, isAsciiLower :: Char -> Bool
isAscii c = ord c < 128
isLatin1 c = ord c < 256
isAsciiUpper c = c >= 'A' && c <= 'Z'
isAsciiLower c = c >= 'a' && c <= 'z'

-- The number of the category, in the order of GeneralCategory. ASCII does not read the table.
-- A `Char` outside Unicode is not assigned.
category :: Char -> Int
category c
  | n < 0 || n > 1114111 = 29
  | n >= 128 = recordCategory (charRecord n)
  | isAsciiLower c = 1
  | isAsciiUpper c = 0
  | isDigit c = 8
  | n < 32 || n == 127 = 25
  | otherwise = case c of
      ' ' -> 22
      '_' -> 11
      '-' -> 12
      '(' -> 13
      '[' -> 13
      '{' -> 13
      ')' -> 14
      ']' -> 14
      '}' -> 14
      '+' -> 18
      '<' -> 18
      '=' -> 18
      '>' -> 18
      '|' -> 18
      '~' -> 18
      '$' -> 19
      '^' -> 20
      '`' -> 20
      _ -> 17
  where
    n = ord c

generalCategory :: Char -> GeneralCategory
generalCategory c = case category c of
  0 -> UppercaseLetter
  1 -> LowercaseLetter
  2 -> TitlecaseLetter
  3 -> ModifierLetter
  4 -> OtherLetter
  5 -> NonSpacingMark
  6 -> SpacingCombiningMark
  7 -> EnclosingMark
  8 -> DecimalNumber
  9 -> LetterNumber
  10 -> OtherNumber
  11 -> ConnectorPunctuation
  12 -> DashPunctuation
  13 -> OpenPunctuation
  14 -> ClosePunctuation
  15 -> InitialQuote
  16 -> FinalQuote
  17 -> OtherPunctuation
  18 -> MathSymbol
  19 -> CurrencySymbol
  20 -> ModifierSymbol
  21 -> OtherSymbol
  22 -> Space
  23 -> LineSeparator
  24 -> ParagraphSeparator
  25 -> Control
  26 -> Format
  27 -> Surrogate
  28 -> PrivateUse
  _ -> NotAssigned

isUpper, isLower, isAlpha, isLetter, isAlphaNum :: Char -> Bool
isUpper c = let k = category c in k == 0 || k == 2
isLower c = category c == 1
isAlpha c = category c <= 4
isLetter = isAlpha
isAlphaNum c = let k = category c in k <= 4 || (k >= 8 && k <= 10)

isMark, isNumber, isPunctuation, isSymbol, isSeparator :: Char -> Bool
isMark c = let k = category c in k >= 5 && k <= 7
isNumber c = let k = category c in k >= 8 && k <= 10
isPunctuation c = let k = category c in k >= 11 && k <= 17
isSymbol c = let k = category c in k >= 18 && k <= 21
isSeparator c = let k = category c in k >= 22 && k <= 24

isControl, isPrint :: Char -> Bool
isControl c = category c == 25
isPrint c = category c <= 22

-- The properties Uppercase and Lowercase of Unicode.
isUpperCase, isLowerCase :: Char -> Bool
isUpperCase c = if isAscii c then isAsciiUpper c else flags c `elem` [1, 3]
isLowerCase c = if isAscii c then isAsciiLower c else flags c >= 2

flags :: Char -> Int
flags c = let n = ord c in if n > 1114111 then 0 else recordFlags (charRecord n)

toUpper, toLower, toTitle :: Char -> Char
toUpper c
  | isAscii c = if isAsciiLower c then prim'chr (ord c - 32) else c
  | otherwise = moveBy recordUpper c
toLower c
  | isAscii c = if isAsciiUpper c then prim'chr (ord c + 32) else c
  | otherwise = moveBy recordLower c
toTitle c
  | isAscii c = toUpper c
  | otherwise = moveBy recordTitle c

moveBy :: (Int -> Int) -> Char -> Char
moveBy difference c =
  let n = ord c in if n > 1114111 then c else prim'chr (n + difference (charRecord n))

digitToInt :: Char -> Int
digitToInt c
  | isDigit c = ord c - ord '0'
  | c >= 'a' && c <= 'f' = ord c - ord 'a' + 10
  | c >= 'A' && c <= 'F' = ord c - ord 'A' + 10
  | otherwise = error ("Char.digitToInt: not a digit " ++ show c)

intToDigit :: Int -> Char
intToDigit n
  | n >= 0 && n <= 9 = prim'chr (ord '0' + n)
  | n >= 10 && n <= 15 = prim'chr (ord 'a' + n - 10)
  | otherwise = error ("Char.intToDigit: not a digit " ++ show n)

readLitChar :: String -> [(Char, String)]
readLitChar s = [(c, rest) | (c, _, rest) <- litChar s]

lexLitChar :: String -> [(String, String)]
lexLitChar s = [(used, rest) | (_, used, rest) <- litChar s]

-- A character of a literal, its text, and what follows it and the `\&`s after it.
litChar :: String -> [(Char, String, String)]
litChar [] = []
litChar ('\\' : s) = [(c, '\\' : used, dropEmpties rest) | (c, used, rest) <- escape s]
litChar (c : s) = [(c, [c], dropEmpties s)]

dropEmpties :: String -> String
dropEmpties ('\\' : '&' : s) = dropEmpties s
dropEmpties s = s

escape :: String -> [(Char, String, String)]
escape [] = []
escape ('^' : c : s) | c >= '@' && c <= '_' = [(prim'chr (ord c - 64), ['^', c], s)]
escape s@(c : cs) = case lookup c (zip "abfnrtv\\\"'" "\a\b\f\n\r\t\v\\\"'") of
  Just r -> [(r, [c], cs)]
  Nothing
    | isDigit c -> number 10 isDigit "" s
    | c == 'o' || c == 'O' -> number 8 isOctDigit [c] cs
    | c == 'x' || c == 'X' -> number 16 isHexDigit [c] cs
    | otherwise -> take 1 [(r, name, drop (length name) s) | (r, name) <- names, name == take (length name) s]
  where
    -- SOH comes before SO.
    names =
      ('\DEL', "DEL") : (' ', "SP") : ('\SOH', "SOH") : zip ['\NUL' ..] prim'asciiNames

number :: Int -> (Char -> Bool) -> String -> String -> [(Char, String, String)]
number base isBaseDigit prefix s = case span isBaseDigit s of
  ([], _) -> []
  (ds, rest) -> [(prim'chr n, prefix ++ ds, rest) | n <= 1114111]
    where
      n = foldl (\acc d -> min 1114112 (acc * base + digitToInt d)) 0 ds
