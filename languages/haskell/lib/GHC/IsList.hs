{-# LANGUAGE TypeFamilies #-}
-- GHC.IsList: the class of `OverloadedLists` (ADR 0183).
module GHC.IsList
  ( IsList (..)
  ) where

class IsList l where
  type Item l
  fromList :: [Item l] -> l
  fromListN :: Int -> [Item l] -> l
  fromListN _ = fromList
  toList :: l -> [Item l]

instance IsList [a] where
  type Item [a] = a
  fromList xs = xs
  fromListN _ xs = xs
  toList xs = xs
