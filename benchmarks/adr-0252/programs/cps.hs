{-# LANGUAGE BangPatterns #-}
{-# NOINLINE k #-}
k :: Int -> (Int -> Int) -> Int
k !n c = if n < 2 then c 1 else k (n - 1) (\ !a -> k (n - 2) (\ !b -> c (a + b)))
main :: IO ()
main = print (k 25 (\x -> x))
