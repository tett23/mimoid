module Main where

-- | The running totals of the list from a start.
solve :: Int -> [Int] -> [Int]
solve _ [] = []
solve s (x : xs) = let t = s + x in t : solve t xs

-- | Moves every total by the same distance.
movedBy :: Int -> [Int] -> [Int]
movedBy d ys = map (+ d) ys

main :: IO ()
main = do
  print (solve 3 [1, 2, 3])
  print (movedBy 10 (solve 3 [1, 2, 3]))
  print (solve 13 [1, 2, 3])
