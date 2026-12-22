{-# LANGUAGE TransformListComp #-}
main = print [x | x <- [1,2,3], then reverse]
