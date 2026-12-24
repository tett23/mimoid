-- Data.Void (ADR 0069).
module Data.Void
  ( Void
  , absurd
  , vacuous
  ) where

data Void

instance Eq Void where
  _ == _ = True

instance Ord Void where
  compare _ _ = EQ

instance Show Void where
  showsPrec _ v = v `seq` showString "Void"

instance Semigroup Void where
  a <> _ = a

absurd :: Void -> a
absurd _ = error "Data.Void.absurd"

vacuous :: Functor f => f Void -> f a
vacuous = fmap absurd
