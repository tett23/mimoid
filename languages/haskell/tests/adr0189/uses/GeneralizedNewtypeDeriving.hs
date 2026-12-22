{-# LANGUAGE GeneralizedNewtypeDeriving #-}
newtype A = A Int deriving (Eq, Show, Num)
main = print (A 1 + 2)
