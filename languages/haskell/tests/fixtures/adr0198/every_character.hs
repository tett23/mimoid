module Main where

import Data.Text (Text)
import qualified Data.Text as T
import qualified Data.Text.Lazy as L

-- A hash of the characters that every character becomes.
hash :: (Text -> Text) -> Int
hash f = go 0 7
  where
    go n h
      | n > 0x10FFFF = h
      | otherwise = go (n + 256) (T.foldl' step h (f (T.pack (map toEnum [n .. n + 255]))))
    step h c = (h * 31 + fromEnum c) `rem` 1000000007

main :: IO ()
main = do
  print (hash T.toUpper)
  print (hash T.toLower)
  print (hash T.toCaseFold)
  print (T.toTitle (T.pack "\454 \307 stra\223e, o'neill"), L.toTitle (L.pack "\7838 x"))
  print (hash id)
