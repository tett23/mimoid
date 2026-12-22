{-# LANGUAGE NullaryTypeClasses #-}
class C where c :: Int
instance C where c = 4
main = print c
