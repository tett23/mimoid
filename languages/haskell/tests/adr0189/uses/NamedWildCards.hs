{-# LANGUAGE NamedWildCards, PartialTypeSignatures #-}
f :: _a -> _a
f x = not x
main = print (f True)
