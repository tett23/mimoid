import Data.Char (toUpper)
main = interact (unlines . map (map toUpper) . lines)
