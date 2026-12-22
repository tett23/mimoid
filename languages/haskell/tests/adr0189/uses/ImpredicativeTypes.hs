{-# LANGUAGE ImpredicativeTypes #-}
xs :: [forall a. a -> a]
xs = [id, \x -> x]
main = print (length xs, (head xs) 1)
