-- Showing and reading numbers (ADR 0049, ADR 0197).
module Numeric
  ( Floating (..)
  , floatToDigits
  , intToDigit
  , lexDigits
  , readBin
  , readDec
  , readFloat
  , readHex
  , readInt
  , readOct
  , readSigned
  , showBin
  , showEFloat
  , showFFloat
  , showFFloatAlt
  , showFloat
  , showGFloat
  , showGFloatAlt
  , showHFloat
  , showHex
  , showInt
  , showIntAtBase
  , showOct
  , showSigned
  ) where

import Data.Char (digitToInt, intToDigit, isAlpha, isAlphaNum, isDigit, isHexDigit, isOctDigit, isSpace)

-- The digits of a number that is not negative, in the base.
showIntAtBase :: Integral a => a -> (Int -> Char) -> a -> ShowS
showIntAtBase base toChr n0 r0
  | base <= 1 =
      errorWithoutStackTrace
        ("GHC.Internal.Numeric.showIntAtBase: applied to unsupported base " ++ show (toInteger base))
  | n0 < 0 =
      errorWithoutStackTrace
        ("GHC.Internal.Numeric.showIntAtBase: applied to negative number " ++ show (toInteger n0))
  | otherwise = go n0 r0
  where
    go n r =
      let q = n `quot` base
          c = toChr (fromIntegral (n `rem` base))
      in c `seq` (if q == 0 then c : r else go q (c : r))

showHex, showOct, showBin, showInt :: Integral a => a -> ShowS
showHex = showIntAtBase 16 intToDigit
showOct = showIntAtBase 8 intToDigit
showBin = showIntAtBase 2 intToDigit
showInt n r
  | n < 0 = errorWithoutStackTrace "GHC.Internal.Numeric.showInt: can't show negative numbers"
  | otherwise = shows (toInteger n) r

showSigned :: Real a => (a -> ShowS) -> Int -> a -> ShowS
showSigned showPos p x
  | x < 0 = showParen (p > 6) (showChar '-' . showPos (negate x))
  | otherwise = showPos x

readInt :: Num a => a -> (Char -> Bool) -> (Char -> Int) -> ReadS a
readInt base isBaseDigit value s = case span isBaseDigit s of
  ([], _) -> []
  (ds, rest) -> [(foldl' (\acc c -> acc * base + fromIntegral (value c)) 0 ds, rest)]

readHex, readDec, readOct, readBin :: (Eq a, Num a) => ReadS a
readHex = readInt 16 isHexDigit digitToInt
readDec = readInt 10 isDigit digitToInt
readOct = readInt 8 isOctDigit digitToInt
readBin = readInt 2 (`elem` "01") digitToInt

lexDigits :: ReadS String
lexDigits s = case span isDigit s of
  ([], _) -> []
  r -> [r]

-- A number without a sign: exact in a Rational, and rounded once in a Double and a Float (ADR 0188).
readFloat :: RealFrac a => ReadS a
readFloat s = prim'readUnsigned fromInteger prim'fromWritten (dropWhile isSpace s)

-- A token that the reader reads completely, behind a '-' or not, in parentheses or not.
readSigned :: Real a => ReadS a -> ReadS a
readSigned readPos s = signed s ++ inside
  where
    signed r = token r ++ [(negate x, t) | ("-", more) <- lexToken r, (x, t) <- token more]
    token r = [(n, t) | (str, t) <- lexToken r, (n, "") <- readPos str]
    inside =
      [ (x, u)
      | ("(", r) <- lexToken s, (x, t) <- readSigned readPos r, (")", u) <- lexToken t
      ]

-- The first token and the rest, as GHC's lex.
lexToken :: ReadS String
lexToken s = case dropWhile isSpace s of
  [] -> [("", "")]
  t@(c:cs)
    | c `elem` ",;()[]{}`" -> [([c], cs)]
    | isSymbolChar c -> [span isSymbolChar t]
    | c == '"' || c == '\'' -> quoted c [c] cs
    | isAlpha c || c == '_' -> [span (\d -> isAlphaNum d || d == '_' || d == '\'') t]
    | isDigit c ->
        [ (take (length t - length rest) t, rest)
        | ((), rest) <- prim'readUnsigned (const ()) (\_ _ _ _ _ -> ()) t
        ]
    | otherwise -> []
  where
    isSymbolChar d = d `elem` "!@#$%&*+./<=>?\\^|:-~"
    quoted q acc r = case r of
      '\\':d:more -> quoted q (d : '\\' : acc) more
      d:more
        | d == q -> [(reverse (d : acc), more)]
        | otherwise -> quoted q (d : acc) more
      [] -> []

-- The digits of a number that is not negative in the base, and the place of the point before
-- them. They are the shortest digits that read back as the same number.
floatToDigits :: RealFloat a => Integer -> a -> ([Int], Int)
floatToDigits base x = case decodeFloat x of
  (m, e) ->
    let p = floatDigits x
        least = fst (floatRange x) - p
        -- The estimate of GHC for the other bases. It may be one too great, which gives a 0 as the
        -- first digit.
        cut = max 0 (least - e)
        size = log (fromInteger (m `quot` 2 ^ cut + 1)) + fromIntegral (e + cut) * log 2 :: Float
        ratio = realToFrac (size / log (fromInteger base)) :: Double
        near = fromEnum ratio
        guess = if fromIntegral near < ratio then near + 1 else near
    in if base == 10 then prim'decimalDigits p least m e
       else prim'floatToDigits base guess p least m e

showEFloat, showFFloat, showGFloat, showFFloatAlt, showGFloatAlt :: RealFloat a => Maybe Int -> a -> ShowS
showEFloat decimals x = showString (formatFloat inExponent False decimals x)
showFFloat decimals x = showString (formatFloat inFixed False decimals x)
showGFloat decimals x = showString (formatFloat inEither False decimals x)
showFFloatAlt decimals x = showString (formatFloat inFixed True decimals x)
showGFloatAlt decimals x = showString (formatFloat inEither True decimals x)

showFloat :: RealFloat a => a -> ShowS
showFloat x = showString (formatFloat inEither False Nothing x)

-- A number in the form that the first argument gives to its digits. With the second argument, a
-- point stays before no digits.
formatFloat
  :: RealFloat a => (Bool -> Maybe Int -> [Int] -> Int -> String) -> Bool -> Maybe Int -> a -> String
formatFloat form alt decimals x
  | isNaN x = "NaN"
  | isInfinite x = if x < 0 then "-Infinity" else "Infinity"
  | x < 0 || isNegativeZero x = '-' : positive (negate x)
  | otherwise = positive x
  where
    positive y = case floatToDigits 10 y of (is, e) -> form alt decimals is e

inEither, inExponent, inFixed :: Bool -> Maybe Int -> [Int] -> Int -> String
inEither alt decimals is e
  | e < 0 || e > 7 = inExponent alt decimals is e
  | otherwise = inFixed alt decimals is e

inExponent _ Nothing is e = prim'showExponent (written is) e
inExponent _ (Just n) [0] _
  | n <= 0 = "0e0"
  | otherwise = "0." ++ replicate n '0' ++ "e0"
inExponent _ (Just n) is e =
  case roundTo (if n <= 0 then 1 else n + 1) is of
    (up, ds) -> case written (if up > 0 then init ds else ds) of
      d:rest -> d : (if n <= 0 then rest else '.' : rest) ++ 'e' : show (e - 1 + up)
      [] -> ""

inFixed _ Nothing is e = prim'showPositional (written is) e
inFixed alt (Just n) is e
  | e >= 0 = case roundTo (places + e) is of
      (up, ds) -> case splitAt (e + up) (written ds) of
        (whole, part) -> (if null whole then "0" else whole) ++ pointed part
  | otherwise = case roundTo places (replicate (negate e) 0 ++ is) of
      (up, ds) -> case written (if up > 0 then ds else 0 : ds) of
        d:part -> d : pointed part
        [] -> ""
  where
    places = max n 0
    pointed part = if null part && not alt then "" else '.' : part

written :: [Int] -> String
written = map (\d -> prim'chr (48 + d))

-- The first n digits after rounding, ties to even, and 1 with one digit more when they
-- overflow.
roundTo :: Int -> [Int] -> (Int, [Int])
roundTo n is = case go n True is of
  (1, ds) -> (1, 1 : ds)
  r -> r
  where
    go k _ [] = (0, replicate k 0)
    go 0 isEven (d:ds)
      | d == 5 && isEven && all (== 0) ds = (0, [])
      | otherwise = (if d >= 5 then 1 else 0, [])
    go k _ (d:ds) = case go (k - 1) (even d) ds of
      (up, rest) -> if d + up == 10 then (1, 0 : rest) else (0, d + up : rest)

showHFloat :: RealFloat a => a -> ShowS
showHFloat x
  | isNaN x = showString "NaN"
  | isInfinite x = showString (if x < 0 then "-Infinity" else "Infinity")
  | x < 0 || isNegativeZero x = showChar '-' . positive (negate x)
  | otherwise = positive x
  where
    positive y
      | y == 0 = showString "0x0p+0"
      | otherwise = case floatToDigits 2 y of
          (_:ds, e) -> showString "0x1" . showString (part ds) . showChar 'p' . shows (e - 1)
          _ -> id
    part ds = if all (== 0) ds then "" else '.' : inFours ds
    inFours (a:b:c:d:rest) = showHex (8 * a + 4 * b + 2 * c + d) (inFours rest)
    inFours [] = ""
    inFours ds = inFours (take 4 (ds ++ [0, 0, 0]))
