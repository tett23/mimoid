{-# LANGUAGE TypeFamilies #-}
type family F a
type instance F Int = Bool
g :: F Int -> Bool
g = not
main = print (g True)
