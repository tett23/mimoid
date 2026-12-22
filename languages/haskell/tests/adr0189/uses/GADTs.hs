{-# LANGUAGE GADTs #-}
data E a where { I :: Int -> E Int; B :: Bool -> E Bool }
ev :: E a -> a
ev (I n) = n
ev (B b) = b
main = print (ev (I 3))
