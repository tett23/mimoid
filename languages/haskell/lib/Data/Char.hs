-- Characters (ADR 0049, ADR 0069).
module Data.Char
  ( ord
  , chr
  , isDigit
  , isOctDigit
  , isHexDigit
  , isSpace
  , isUpper
  , isLower
  , isAlpha
  , isAlphaNum
  , isPrint
  , isControl
  , isAscii
  , isAsciiUpper
  , isPunctuation
  , isSymbol
  , toUpper
  , toLower
  , digitToInt
  , intToDigit
  , GeneralCategory (..)
  , generalCategory
  , Char
  ) where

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

isSpace :: Char -> Bool
isSpace c = c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\f' || c == '\v' || ord c == 160

isUpper, isLower, isAlpha, isAlphaNum :: Char -> Bool
isUpper c = c >= 'A' && c <= 'Z'
isLower c = c >= 'a' && c <= 'z'
isAlpha c = isUpper c || isLower c
isAlphaNum c = isAlpha c || isDigit c

isAscii :: Char -> Bool
isAscii c = ord c < 128

isAsciiUpper :: Char -> Bool
isAsciiUpper c = c >= 'A' && c <= 'Z'

isControl :: Char -> Bool
isControl c = let n = ord c in n < 32 || (n >= 127 && n <= 159)

isPrint :: Char -> Bool
isPrint c = let n = ord c in n >= 32 && not (n >= 127 && n <= 159)

isPunctuation :: Char -> Bool
isPunctuation c = case generalCategory c of
  ConnectorPunctuation -> True
  DashPunctuation -> True
  OpenPunctuation -> True
  ClosePunctuation -> True
  InitialQuote -> True
  FinalQuote -> True
  OtherPunctuation -> True
  _ -> False

isSymbol :: Char -> Bool
isSymbol c = case generalCategory c of
  MathSymbol -> True
  CurrencySymbol -> True
  ModifierSymbol -> True
  OtherSymbol -> True
  _ -> False

generalCategory :: Char -> GeneralCategory
generalCategory c
  | isUpper c = UppercaseLetter
  | isLower c = LowercaseLetter
  | isDigit c = DecimalNumber
  | c == ' ' || ord c == 160 = Space
  | isControl c = Control
  | c == '_' = ConnectorPunctuation
  | c == '-' = DashPunctuation
  | c == '(' || c == '[' || c == '{' = OpenPunctuation
  | c == ')' || c == ']' || c == '}' = ClosePunctuation
  | c == '!' || c == '"' || c == '#' || c == '%' || c == '&' || c == '\''
      || c == '*' || c == ',' || c == '.' || c == '/' || c == ':' || c == ';'
      || c == '?' || c == '@' || c == '\\' = OtherPunctuation
  | c == '+' || c == '<' || c == '=' || c == '>' || c == '|' || c == '~' = MathSymbol
  | c == '$' = CurrencySymbol
  | c == '^' || c == '`' = ModifierSymbol
  | ord c > 127 = OtherLetter
  | otherwise = OtherSymbol

toUpper, toLower :: Char -> Char
toUpper c = if isLower c then prim'chr (ord c - 32) else c
toLower c = if isUpper c then prim'chr (ord c + 32) else c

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
