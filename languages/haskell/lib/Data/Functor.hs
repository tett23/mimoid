-- Data.Functor (ADR 0069).
module Data.Functor
  ( Functor (..)
  , (<$)
  , (<$>)
  , ($>)
  , (<&>)
  , void
  ) where

import Prelude (Functor (..), (<$), (<$>), flip)

($>) :: Functor f => f a -> b -> f b
($>) = flip (<$)

(<&>) :: Functor f => f a -> (a -> b) -> f b
(<&>) = flip fmap

void :: Functor f => f a -> f ()
void x = () <$ x
