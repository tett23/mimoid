{-# LANGUAGE PostfixOperators #-}
(!) :: Int -> Int
(!) n = product [1..n]
main = print ((5 !))
