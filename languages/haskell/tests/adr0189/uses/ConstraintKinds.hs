{-# LANGUAGE ConstraintKinds #-}
type S a = (Show a, Eq a)
f :: S a => a -> String
f x = if x == x then show x else ""
main = putStrLn (f (1::Int))
