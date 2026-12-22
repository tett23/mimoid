{-# LANGUAGE DatatypeContexts #-}
data Eq a => T a = T a
main = case T 1 of T n -> print n
