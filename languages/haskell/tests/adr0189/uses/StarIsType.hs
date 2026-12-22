{-# LANGUAGE StarIsType, KindSignatures #-}
data P (f :: * -> *) = P
main = case (P :: P Maybe) of P -> print 1
