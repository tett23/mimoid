{-# LANGUAGE ParallelListComp #-}
main = print [(x,y) | x <- [1,2] | y <- "ab"]
