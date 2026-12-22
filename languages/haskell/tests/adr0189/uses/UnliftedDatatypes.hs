{-# LANGUAGE UnliftedDatatypes #-}
import GHC.Exts
type U :: UnliftedType
data U = U Int
f :: U -> Int
f (U n) = n
main = print (f (U 1))
