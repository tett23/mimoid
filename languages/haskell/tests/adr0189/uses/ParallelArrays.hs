{-# LANGUAGE ParallelArrays #-}
main = print [(x,y) | x <- [1,2] | y <- "ab"]
