import Data.List (mapAccumL, partition)
import qualified Data.Map as M

n :: Int
n = 100000

xs :: [Int]
xs = [1 .. n]

main :: IO ()
main = do
  print (foldr (+) 0 xs)
  print (foldl (+) 0 xs)
  print (fmap length (mapM (\x -> if x > n then Nothing else Just x) xs))
  print (let (a, b) = partition even xs in (length a, length b))
  print (iterate (+ 1) 0 !! n)
  print (fst (mapAccumL (\a x -> (a + x, x)) 0 xs))
  print (M.foldr (+) 0 (M.fromList (zip xs xs)))
