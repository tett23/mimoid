module Main where
import Data.Char
import Data.List (foldl')

-- One number for the answers of a function for all the 1,114,112 characters.
digest :: String -> (Char -> Int) -> IO ()
digest name f = putStrLn (name ++ " " ++ show (foldl' step 7 [minBound .. maxBound]))
  where
    step h c = (h * 31 + f c) `rem` 1000000007

-- The answers of the predicates as the bits of a number.
answers :: Char -> Int
answers c = foldl' (\n p -> n * 2 + fromEnum (p c)) 0 predicates

predicates :: [Char -> Bool]
predicates =
  [ isControl, isSpace, isLower, isLowerCase, isUpper, isUpperCase, isAlpha, isAlphaNum, isPrint, isDigit
  , isOctDigit, isHexDigit, isLetter, isMark, isNumber, isPunctuation, isSymbol, isSeparator, isAscii
  , isLatin1, isAsciiUpper, isAsciiLower ]

main :: IO ()
main = do
  digest "generalCategory" (fromEnum . generalCategory)
  digest "toUpper, toLower, toTitle" (\c -> ord (toUpper c) + 3 * ord (toLower c) + 7 * ord (toTitle c))
  digest "predicates" answers
  print (length (filter isAlpha ['a' .. '\100000']))
  print (map toUpper "straße é ǆ", map toTitle "ǆ é", map toLower "ÀΣ")
  print (words "a\160b\8195c\12288d\8203e\11f")
