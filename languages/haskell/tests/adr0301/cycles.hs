import qualified Data.Map as M
data T = T Int T
ring :: Int -> T
ring n = let a = T n b; b = T (n + 1) a in a
top :: T -> Int
top (T _ (T k _)) = k
deep :: Int -> Int
deep 0 = 0
deep n = let t = ring n in (top t + deep (n - 1)) `mod` 1000003
build :: Int -> Int
build k = M.foldr (+) 0 (M.fromList [(i, foldr (+) k [1 .. i `mod` 7]) | i <- [1 .. 5000]])
main :: IO ()
main = do
  print (deep 100000)
  print (sum (map build [1 .. 20]))
  let xs = 1 : map (* 2) xs in print (sum (map (`mod` 1009) (take 20000 xs)) :: Int)
