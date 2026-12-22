{-# LANGUAGE QuantifiedConstraints, RankNTypes #-}
f :: (forall a. Show a => Show (g a)) => g Int -> String
f x = show x
main = putStrLn (f (Just 1))
