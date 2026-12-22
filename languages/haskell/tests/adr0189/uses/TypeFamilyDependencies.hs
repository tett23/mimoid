{-# LANGUAGE TypeFamilyDependencies #-}
type family F a = r | r -> a
type instance F Int = Bool
g :: F Int -> Bool
g = not
main = print (g True)
