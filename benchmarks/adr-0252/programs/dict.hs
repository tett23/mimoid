{-# LANGUAGE BangPatterns #-}
{-# NOINLINE go #-}
go :: (Eq a, Num a) => a -> a -> a
go !n !a = if n == 0 then a else go (n - 1) (a * 3 + n)
main :: IO ()
main = print (go (1500000 :: Int) 1)
