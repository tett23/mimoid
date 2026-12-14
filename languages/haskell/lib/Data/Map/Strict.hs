-- Finite maps (ADR 0049): an unbalanced binary search tree with the functions that the
-- existing programs use. The balanced tree of the ADR comes with the rest of the module.
module Data.Map.Strict (Map, empty, insert, findWithDefault) where

data Map k v = Tip | Bin k v (Map k v) (Map k v)

empty :: Map k v
empty = Tip

insert :: Ord k => k -> v -> Map k v -> Map k v
insert k v Tip = prim'seq v (Bin k v Tip Tip)
insert k v (Bin k2 v2 l r) = case compare k k2 of
  LT -> Bin k2 v2 (insert k v l) r
  GT -> Bin k2 v2 l (insert k v r)
  EQ -> prim'seq v (Bin k v l r)

findWithDefault :: Ord k => v -> k -> Map k v -> v
findWithDefault d _ Tip = d
findWithDefault d k (Bin k2 v l r) = case compare k k2 of
  LT -> findWithDefault d k l
  GT -> findWithDefault d k r
  EQ -> v
