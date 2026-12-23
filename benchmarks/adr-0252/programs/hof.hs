compose :: [a -> a] -> a -> a
compose = foldr (.) id
main :: IO ()
main = print (sum (map (compose [(+ 1), (* 2), subtract 3, \x -> x `mod` 1009]) (concatMap (\i -> [i, i + 1, i + 2]) [1 .. 40000 :: Int])))
