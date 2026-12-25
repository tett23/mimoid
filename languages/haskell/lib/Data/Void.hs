-- Data.Void (ADR 0069).
module Data.Void
  ( Void
  , absurd
  , vacuous
  ) where

import GHC.Internal.Exception (Exception)
import Prelude

data Void

instance Eq Void where
  _ == _ = True

instance Ord Void where
  compare _ _ = EQ

instance Show Void where
  showsPrec _ v = v `seq` showString "Void"

-- From ghc-internal 9.1003.0 (ADR 0197).
instance Exception Void

instance Semigroup Void where
  a <> _ = a

absurd :: Void -> a
absurd _ = error "Data.Void.absurd"

vacuous :: Functor f => f Void -> f a
vacuous = fmap absurd
