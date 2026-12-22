{-# LANGUAGE DeriveTraversable #-}
data T a = T a a deriving (Show, Functor, Foldable, Traversable)
main = print (traverse Just (T 1 2))
