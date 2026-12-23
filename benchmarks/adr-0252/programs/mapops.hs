module Main where
import qualified Data.Map as M
-- an ordinary mix of Data.Map
step :: M.Map Int Int -> Int -> M.Map Int Int
step m k = case M.lookup (k `mod` 997) m of
  Nothing -> M.insert (k `mod` 997) k m
  Just v -> if even v then M.adjust (+ k) (k `mod` 997) m else M.delete (k `mod` 997) m
walk :: Int -> Int -> M.Map Int Int -> M.Map Int Int
walk 0 _ m = m
walk n s m = let { s' = (s * 1103 + 12345) `mod` 65536; m' = step m s' } in m' `seq` walk (n - 1) s' m'
main :: IO ()
main = do
  let { a = walk 20000 7 M.empty; b = walk 20000 11 M.empty }
  let u = M.union (M.map (* 2) a) (M.mapMaybe (\v -> if odd v then Just v else Nothing) b)
  print (M.size u, foldl (\s (k, v) -> (s * 3 + k + v) `mod` 1000003) 0 (M.toList u))
  print (sum [M.findWithDefault 0 k u `mod` 101 | k <- [0 .. 9999]])
  print (M.size (M.fromList [(k `div` 3, v) | (k, v) <- M.toList u]))
