{-# LANGUAGE BangPatterns #-}
{-# NOINLINE loop #-}
loop :: (Int -> Int -> Int -> Int) -> Int -> Int -> Int
loop f !n !a = if n == 0 then a else loop f (n - 1) (f a n 3)
{-# NOINLINE mk #-}
mk :: Int -> (Int -> Int -> Int -> Int)
mk k = \x y z -> let !r = x * k + y + z in r `mod` 65521
main :: IO ()
main = print (loop (mk 31) 2000000 1)
