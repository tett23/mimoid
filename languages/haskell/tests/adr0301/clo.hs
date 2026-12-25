myMapM_ :: (a -> IO ()) -> [a] -> IO ()
myMapM_ _ [] = return ()
myMapM_ f (x : xs) = f x >> myMapM_ f xs
strict :: Int -> Int
strict 0 = 0
strict n = 1 + strict (n - 1)
cps :: Int -> (Int -> Int) -> Int
cps 0 k = k 0
cps n k = cps (n - 1) (\r -> k (r + 1))
main :: IO ()
main = do
  myMapM_ (\x -> if x == 100000 then print x else return ()) [1 .. 100000 :: Int]
  ys <- mapM (\x -> return (x + 1)) [1 .. 100000 :: Int]
  print (sum ys)
  print (strict 100000)
  print (cps 100000 id)
