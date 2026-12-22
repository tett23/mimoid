{-# LANGUAGE TypeOperators #-}
type a + b = Either a b
f :: Int + Bool -> Int
f (Left n) = n
f _ = 0
main = print (f (Left 2))
