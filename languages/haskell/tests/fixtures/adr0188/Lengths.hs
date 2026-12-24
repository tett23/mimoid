module Main where

import Data.Char (ord)
import Data.List (foldl')
import Data.Ratio ((%))
import qualified Data.Text as T
import Golem.Length

digest :: Int -> String -> Int
digest = foldl' (\h c -> (h * 131 + ord c) `mod` 1000000007)

-- The sp of an amount in hundredths of the unit, and the texts that golem writes for it.
one :: Unit -> Integer -> String
one u n =
  let sp = toSp u (n % 100)
  in unwords
       [ show (unSp sp)
       , T.unpack (mmText sp)
       , T.unpack (mmCeilText (negate sp))
       , T.unpack (ptText sp)
       , T.unpack (emText (fromSp u sp / 7))
       , show (unSp (zwToSp sp (n % 37)))
       , show (unSp (divSp (negate sp) 7))
       ]

-- One line in full and the digest of the 50 lines from it.
block :: Unit -> Integer -> String
block u n = one u n ++ " | " ++ show (foldl' digest 7 [one u k | k <- [n .. n + 49]])

main :: IO ()
main = mapM_ putStrLn [show u ++ " " ++ block u n | u <- [Pt, Mm, In, Q, H], n <- [1, 51 .. 951]]
