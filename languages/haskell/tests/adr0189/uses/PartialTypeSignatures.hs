{-# LANGUAGE PartialTypeSignatures #-}
f :: _ -> Bool
f x = not x
main = print (f True)
