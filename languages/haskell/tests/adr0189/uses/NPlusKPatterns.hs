{-# LANGUAGE NPlusKPatterns #-}
f :: Int -> Int
f 0 = 0
f (n+1) = n
main = print (f 5)
