{-# LANGUAGE DeriveFoldable #-}
data T a = T a a deriving Foldable
main = print (sum (T 1 2))
