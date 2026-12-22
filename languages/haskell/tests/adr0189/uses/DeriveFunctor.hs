{-# LANGUAGE DeriveFunctor #-}
data T a = T a a deriving (Show, Functor)
main = print (fmap (+1) (T 1 2))
