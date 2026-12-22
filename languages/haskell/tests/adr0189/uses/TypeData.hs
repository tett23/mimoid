{-# LANGUAGE TypeData, KindSignatures #-}
type data N = Z | S
data P (n :: N) = P
main = case (P :: P Z) of P -> print 1
