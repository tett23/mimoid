{-# LANGUAGE LiberalTypeSynonyms #-}
type G f = f Int
type I a = a
x :: G I
x = 3
main = print x
