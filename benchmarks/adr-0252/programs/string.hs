module Main where
import Data.Char (isDigit, ord, toUpper)
-- the lists of characters of ordinary programs
caesar :: Int -> String -> String
caesar k = map (\c -> if isDigit c then toEnum (48 + (ord c - 48 + k) `mod` 10) else toUpper c)
line :: Int -> String
line i = "row " ++ show i ++ ": " ++ concatMap (\k -> show (i * k) ++ " ") [1 .. 10]
hash :: String -> Int
hash = foldl (\h c -> (h * 31 + ord c) `mod` 1000003) 7
main :: IO ()
main = do
  let ls = map line [1 .. 2000]
  print (hash (unlines (map (caesar 3) ls)))
  print (sum (map (length . words) (lines (unlines ls))))
  print (hash (reverse (concat (filter (elem '7') ls))))
