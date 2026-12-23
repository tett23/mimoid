module M (run) where
run :: Int -> Int
run n = sum [x * y | x <- [1 .. n], y <- [1 .. 100], odd (x + y)]
