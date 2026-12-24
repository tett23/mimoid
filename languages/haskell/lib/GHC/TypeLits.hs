{-# LANGUAGE AllowAmbiguousTypes #-}
-- GHC.TypeLits: the strings in types (ADR 0183).
module GHC.TypeLits
  ( Symbol
  , KnownSymbol
  , symbolVal
  ) where

data Symbol

-- The compiler makes the dictionary for a string in a type.
class KnownSymbol s where
  symbolText :: String

symbolVal :: forall s proxy. KnownSymbol s => proxy s -> String
symbolVal _ = symbolText @s
