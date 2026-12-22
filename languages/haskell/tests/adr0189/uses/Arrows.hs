{-# LANGUAGE Arrows #-}
import Control.Arrow
f :: Int -> Int
f = proc x -> do { y <- (+1) -< x; returnA -< y * 2 }
main = print (f 3)
