module Main where

import Data.Ord (Down (..))

nan :: Double
nan = 0 / 0

row :: (Ord a) => (a -> String) -> a -> a -> String
row name x y =
  unwords [show [x < y, x <= y, x > y, x >= y], show (compare x y), name (min x y), name (max x y)]

main :: IO ()
main = do
  mapM_ putStrLn [row (\(Down a) -> show a) (Down x) (Down y) | x <- [nan, 1, 2], y <- [nan, 1, 2]]
  mapM_ putStrLn
    [row (\(Down a) -> show a) (Down x) (Down y) | x <- [[nan], [1], []], y <- [[nan], [1], []]]
