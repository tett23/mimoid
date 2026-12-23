module Main where
import qualified Data.Map as M
gen :: Int -> Int -> [Int]
gen 0 _ = []
gen n s = let s' = (s * 1103 + 12345) `mod` 65536 in s' `seq` (s' `mod` 500 : gen (n - 1) s')
count :: [Int] -> M.Map Int Int -> M.Map Int Int
count ks m = foldl (\t k -> M.insertWith (+) k 1 t) m ks
main :: IO ()
main = print (sum (M.elems (count (gen 20000 7) M.empty)))
