{-# LANGUAGE DerivingVia #-}
import Data.Monoid
newtype A = A Int deriving (Semigroup) via (Sum Int)
main = case A 1 <> A 2 of A n -> print n
