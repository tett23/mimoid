{-# LANGUAGE BangPatterns #-}
{-# NOINLINE loop #-}
loop :: (Int -> Int) -> Int -> Int -> Int
loop f !n !a = if n == 0 then a else loop f (n - 1) (f a)
{-# NOINLINE mk #-}
mk :: Int -> Int -> (Int -> Int)
mk k m = \x -> let !y = x * k + m in y `mod` 65521
main :: IO ()
main = print (loop (mk 31 7) 3000000 1)
