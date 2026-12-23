-- Data.Function (ADR 0069).
module Data.Function
  ( id
  , const
  , (.)
  , ($)
  , flip
  , fix
  , on
  , (&)
  ) where

import Prelude (id, const, (.), ($), flip)

infixl 0 `on`
infixl 1 &

fix :: (a -> a) -> a
fix f = let x = f x in x

on :: (b -> b -> c) -> (a -> b) -> a -> a -> c
on op f x y = op (f x) (f y)

(&) :: a -> (a -> b) -> b
x & f = f x
