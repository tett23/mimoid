{-# LANGUAGE OverlappingInstances, FlexibleInstances #-}
class C a where c :: a -> Int
instance C [a] where c _ = 1
instance C [Char] where c _ = 2
main = print (c "abc", c [True])
