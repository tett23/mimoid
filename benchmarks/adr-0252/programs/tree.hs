{-# LANGUAGE BangPatterns #-}
data T = L | N !T !Int !T
{-# NOINLINE ins #-}
ins :: (Int -> Int -> Bool) -> Int -> T -> T
ins _ !x L = N L x L
ins lt !x t@(N l y r) = if lt x y then N (ins lt x l) y r else if lt y x then N l y (ins lt x r) else t
sz :: T -> Int
sz L = 0
sz (N l _ r) = sz l + 1 + sz r
build :: Int -> Int -> T -> T
build !n !s !t = if n == 0 then t else let !s' = (s * 1103 + 12345) `mod` 65536 in build (n - 1) s' (ins (\a b -> a < b) s' t)
main :: IO ()
main = print (sz (build 60000 7 L))
