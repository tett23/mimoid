{-# LANGUAGE DefaultSignatures #-}
class C a where { m :: a -> String; default m :: Show a => a -> String; m = show }
instance C Int
main = putStrLn (m (1::Int))
