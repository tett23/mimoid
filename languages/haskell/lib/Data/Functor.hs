-- Data.Functor (ADR 0069).
module Data.Functor
  ( Functor (..)
  , (<$)
  , (<$>)
  , ($>)
  , (<&>)
  , unzip
  , void
  ) where

import Prelude (Functor (..), (<$), (<$>), flip, fst, snd)

infixl 4 $>
infixl 1 <&>

($>) :: Functor f => f a -> b -> f b
($>) = flip (<$)

(<&>) :: Functor f => f a -> (a -> b) -> f b
(<&>) = flip fmap

void :: Functor f => f a -> f ()
void x = () <$ x

unzip :: Functor f => f (a, b) -> (f a, f b)
unzip xs = (fst <$> xs, snd <$> xs)
