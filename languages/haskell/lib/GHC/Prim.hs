{-# LANGUAGE MagicHash #-}
-- GHC.Prim (ADR 0132): primitive unboxed state token and RealWorld tag.
module GHC.Prim
  ( State#
  , RealWorld
  ) where

data State# s
data RealWorld
