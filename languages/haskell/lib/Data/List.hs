-- Functions on lists (ADR 0049, ADR 0069).
module Data.List
  ( partition
  , sortOn
  , sortBy
  , sort
  , intercalate
  , intersperse
  , nub
  , group
  , find
  , elemIndex
  , lookup
  , transpose
  , unfoldr
  , foldl'
  , foldl1
  , foldr1
  , cycle
  , splitAt
  , span
  , break
  , takeWhile
  , dropWhile
  , unzip
  , inits
  , mapAccumL
  , (!!)
  , (++)
  , all
  , and
  , any
  , concat
  , concatMap
  , drop
  , elem
  , filter
  , foldl
  , foldr
  , head
  , init
  , iterate
  , last
  , length
  , lines
  , map
  , maximum
  , minimum
  , notElem
  , null
  , or
  , product
  , repeat
  , replicate
  , reverse
  , scanl
  , scanl1
  , scanr
  , scanr1
  , sum
  , tail
  , take
  , unlines
  , unwords
  , words
  , zip
  , zip3
  , zipWith
  ) where

import Prelude

partition :: (a -> Bool) -> [a] -> ([a], [a])
partition p xs = foldr select ([], []) xs
  where
    select x (ts, fs) = if p x then (x : ts, fs) else (ts, x : fs)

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

sortBy :: (a -> a -> Ordering) -> [a] -> [a]
sortBy _ [] = []
sortBy _ [x] = [x]
sortBy cmp xs = case halve xs of
  (as, bs) -> mergeBy cmp (sortBy cmp as) (sortBy cmp bs)

mergeBy :: (a -> a -> Ordering) -> [a] -> [a] -> [a]
mergeBy _ [] ys = ys
mergeBy _ xs [] = xs
mergeBy cmp (x:xs) (y:ys) = case cmp x y of
  GT -> y : mergeBy cmp (x : xs) ys
  _ -> x : mergeBy cmp xs (y : ys)

sort :: Ord a => [a] -> [a]
sort = sortBy compare

intersperse :: a -> [a] -> [a]
intersperse _ [] = []
intersperse sep (x:xs) = x : prependToAll sep xs
  where
    prependToAll _ [] = []
    prependToAll s (y:ys) = s : y : prependToAll s ys

intercalate :: [a] -> [[a]] -> [a]
intercalate xs xss = concat (intersperse xs xss)

nub :: Eq a => [a] -> [a]
nub [] = []
nub (x:xs) = x : nub (filter (/= x) xs)

group :: Eq a => [a] -> [[a]]
group [] = []
group (x:xs) = let (ys, zs) = span (== x) xs in (x : ys) : group zs

find :: (a -> Bool) -> [a] -> Maybe a
find _ [] = Nothing
find p (x:xs) = if p x then Just x else find p xs

elemIndex :: Eq a => a -> [a] -> Maybe Int
elemIndex x = go 0
  where
    go _ [] = Nothing
    go i (y:ys) = if x == y then Just i else go (i + 1) ys

transpose :: [[a]] -> [[a]]
transpose [] = []
transpose ([]:xss) = transpose xss
transpose ((x:xs):xss) =
  (x : [h | (h:_) <- xss]) : transpose (xs : [t | (_:t) <- xss])

unfoldr :: (b -> Maybe (a, b)) -> b -> [a]
unfoldr f b = case f b of
  Just (a, b') -> a : unfoldr f b'
  Nothing -> []

inits :: [a] -> [[a]]
inits [] = [[]]
inits (x:xs) = [] : map (x :) (inits xs)

mapAccumL :: (s -> a -> (s, b)) -> s -> [a] -> (s, [b])
mapAccumL _ s [] = (s, [])
mapAccumL f s (x:xs) =
  let (s', y) = f s x
      (s'', ys) = mapAccumL f s' xs
  in (s'', y : ys)
