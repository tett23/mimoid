-- Sets (ADR 0049): an unbalanced binary search tree with the functions that the existing
-- programs use. The balanced tree of the ADR comes with the rest of the module.
module Data.Set (Set, fromList, foldl') where

data Set a = Tip | Bin a (Set a) (Set a)

fromList :: Ord a => [a] -> Set a
fromList xs = fromListInto Tip xs

fromListInto :: Ord a => Set a -> [a] -> Set a
fromListInto s [] = s
fromListInto s (x:xs) = let s' = insertSet x s in prim'seq s' (fromListInto s' xs)

insertSet :: Ord a => a -> Set a -> Set a
insertSet x Tip = Bin x Tip Tip
insertSet x (Bin y l r) = case compare x y of
  LT -> Bin y (insertSet x l) r
  GT -> Bin y l (insertSet x r)
  EQ -> Bin y l r

foldl' :: (b -> a -> b) -> b -> Set a -> b
foldl' _ z Tip = z
foldl' f z (Bin x l r) =
  let zl = foldl' f z l
      zx = f zl x
  in prim'seq zl (prim'seq zx (foldl' f zx r))
