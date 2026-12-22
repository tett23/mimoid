{-# LANGUAGE ImplicitParams #-}
f :: (?x :: Int) => Int
f = ?x + 1
main = let ?x = 2 in print f
