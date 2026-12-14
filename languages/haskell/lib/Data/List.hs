-- Functions on lists (ADR 0049).
module Data.List (partition, sortOn) where

partition :: (a -> Bool) -> [a] -> ([a], [a])
partition p xs = foldr (\x acc -> select x acc) ([], []) xs
  where
    select x (ts, fs) = if p x then (x : ts, fs) else (ts, x : fs)

-- A stable merge sort on the keys, each computed once, as GHC's sortOn.
sortOn :: Ord b => (a -> b) -> [a] -> [a]
sortOn f xs = map snd (sortByFst (map (\x -> let y = f x in prim'seq y (y, x)) xs))

sortByFst :: Ord b => [(b, a)] -> [(b, a)]
sortByFst [] = []
sortByFst [x] = [x]
sortByFst xs = case halve xs of
  (as, bs) -> mergeFst (sortByFst as) (sortByFst bs)

halve :: [a] -> ([a], [a])
halve xs = splitAt (length xs `quot` 2) xs

mergeFst :: Ord b => [(b, a)] -> [(b, a)] -> [(b, a)]
mergeFst [] ys = ys
mergeFst xs [] = xs
mergeFst (x:xs) (y:ys) =
  if fst y < fst x then y : mergeFst (x : xs) ys else x : mergeFst xs (y : ys)
