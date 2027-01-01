{-# LANGUAGE PolyKinds #-}
-- Data.Typeable (ADR 0190).
module Data.Typeable
  ( Typeable
  , TypeRep
  , Proxy (..)
  , typeOf
  , typeRep
  , cast
  , gcast
  , gcast1
  , gcast2
  , typeOf1
  ) where

import Data.Proxy (Proxy (..))
import GHC.Internal.Exception (TypeRep, Typeable, cast, gcast, typeOf, typeRep)


-- Move the constructor to the last parameter so gcast compares exactly the
-- constructor representations, without requiring Typeable for the arguments.
newtype Cast1 c a t = Cast1 (c (t a))
newtype Cast2 c a b t = Cast2 (c (t a b))

gcast1 :: (Typeable t, Typeable u) => c (t a) -> Maybe (c (u a))
gcast1 x = case gcast (Cast1 x) of
  Just (Cast1 y) -> Just y
  Nothing -> Nothing

gcast2 :: (Typeable t, Typeable u) => c (t a b) -> Maybe (c (u a b))
gcast2 x = case gcast (Cast2 x) of
  Just (Cast2 y) -> Just y
  Nothing -> Nothing

typeOf1 :: Typeable t => t a -> TypeRep
typeOf1 x = typeRep (constructorProxy x)
  where
    constructorProxy :: t a -> Proxy t
    constructorProxy _ = Proxy
