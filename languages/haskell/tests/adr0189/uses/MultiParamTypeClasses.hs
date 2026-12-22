{-# LANGUAGE MultiParamTypeClasses #-}
class C a b where c :: a -> b -> Int
instance C Int Bool where c n b = if b then n else 0
instance C Int Char where c n _ = n + 5
main = print (c (1::Int) True, c (1::Int) 'a')
