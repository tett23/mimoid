{-# LANGUAGE TypeAbstractions, GADTs #-}
data T where { T :: forall a. Show a => a -> T }
f (T @a x) = show (x :: a)
main = putStrLn (f (T 1))
