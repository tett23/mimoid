{-# LANGUAGE DataKinds, KindSignatures #-}
data N = Z | S N
data P (n :: N) = P
x :: P 'Z
x = P
main = case x of P -> print 1
