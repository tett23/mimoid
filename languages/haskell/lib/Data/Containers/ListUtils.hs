-- Removal of duplicates from lists (ADR 0199). The results are lazy, as in containers 0.7.
module Data.Containers.ListUtils (nubOrd, nubOrdOn, nubInt, nubIntOn) where

import qualified Data.Set.Internal as S

nubOrd :: Ord a => [a] -> [a]
nubOrd = nubOrdOn id

nubOrdOn :: Ord b => (a -> b) -> [a] -> [a]
nubOrdOn f = go S.Tip
  where
    go _ [] = []
    go seen (x : xs)
      | S.member k seen = go seen xs
      | otherwise = x : go (S.insert k seen) xs
      where
        k = f x

nubInt :: [Int] -> [Int]
nubInt = nubOrd

nubIntOn :: (a -> Int) -> [a] -> [a]
nubIntOn = nubOrdOn
