{-# LANGUAGE FunctionalDependencies #-}
class C a b | a -> b where c :: a -> b
instance C Int Bool where c = (> 0)
main = print (c (1 :: Int))
