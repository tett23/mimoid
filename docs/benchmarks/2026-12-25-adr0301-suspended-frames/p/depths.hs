main :: IO ()
main = mapM_ (\n -> print (foldr (+) 0 [1 .. n :: Int])) [0, 1, 99, 100, 101, 200000]
