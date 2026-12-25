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
  , unzip3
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
  , dropWhileEnd
  , elem
  , filter
  , foldl
  , foldr
  , head
  , init
  , isInfixOf
  , isPrefixOf
  , isSuffixOf
  , iterate
  , iterate'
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
  , scanl'
  , scanl1
  , scanr
  , scanr1
  , stripPrefix
  , sum
  , uncons
  , tail
  , take
  , unlines
  , unwords
  , words
  , zip
  , zip3
  , zipWith
  , zipWith3
  , groupBy
  , tails
  , subsequences
  , permutations
  ) where

import Prelude

-- As lazy as that of GHC, but each part skips the elements of the other one with a loop, like
-- `span`.
partition :: (a -> Bool) -> [a] -> ([a], [a])
partition _ [] = ([], [])
partition p (x:xs) =
  let first = p x
      answers = first : map p xs
  in first `seq` (part True answers (x : xs), part False answers (x : xs))
  where
    part want (b:bs) (y:ys) = if b == want then y : part want bs ys else part want bs ys
    part _ _ _ = []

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
group = groupBy (==)

groupBy :: (a -> a -> Bool) -> [a] -> [[a]]
groupBy _ [] = []
groupBy eq (x:xs) = let (ys, zs) = span (eq x) xs in (x : ys) : groupBy eq zs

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
inits xs = [] : (case xs of
  [] -> []
  y:ys -> map (y :) (inits ys))

tails :: [a] -> [[a]]
tails xs = xs : (case xs of
  [] -> []
  _:ys -> tails ys)

subsequences :: [a] -> [[a]]
subsequences xs = [] : nonEmptySubsequences xs

nonEmptySubsequences :: [a] -> [[a]]
nonEmptySubsequences [] = []
nonEmptySubsequences (x:xs) = [x] : foldr f [] (nonEmptySubsequences xs)
  where
    f ys r = ys : (x : ys) : r

permutations :: [a] -> [[a]]
permutations xs0 = xs0 : perms xs0 []
  where
    perms [] _ = []
    perms (t:ts) is = foldr interleave (perms ts (t : is)) (permutations is)
      where
        interleave xs r = let (_, zs) = interleave' id xs r in zs
        interleave' _ [] r = (ts, r)
        interleave' f (y:ys) r =
          let (us, zs) = interleave' (f . (y :)) ys r
          in (y : us, f (t : y : us) : zs)

mapAccumL :: (s -> a -> (s, b)) -> s -> [a] -> (s, [b])
mapAccumL _ s [] = (s, [])
mapAccumL f s (x:xs) =
  let (s', y) = f s x
      (s'', ys) = mapAccumL f s' xs
  in (s'', y : ys)

-- Each value is evaluated before the list that holds it.
iterate' :: (a -> a) -> a -> [a]
iterate' f x = let x' = f x in x' `seq` (x : iterate' f x')

scanl' :: (b -> a -> b) -> b -> [a] -> [b]
scanl' f q ls = q `seq` (q : (case ls of
  [] -> []
  x:xs -> scanl' f (f q x) xs))

stripPrefix :: Eq a => [a] -> [a] -> Maybe [a]
stripPrefix [] ys = Just ys
stripPrefix (x:xs) (y:ys) | x == y = stripPrefix xs ys
stripPrefix _ _ = Nothing

-- Drops from the second list one element for each of the first, and then one for each of the rest.
isSuffixOf :: Eq a => [a] -> [a] -> Bool
isSuffixOf ns hs = case dropLengthMaybe ns hs of
  Nothing -> False
  Just delta -> case dropLengthMaybe delta hs of
    Nothing -> False
    Just end -> ns == end

dropLengthMaybe :: [a] -> [b] -> Maybe [b]
dropLengthMaybe [] ys = Just ys
dropLengthMaybe _ [] = Nothing
dropLengthMaybe (_:xs) (_:ys) = dropLengthMaybe xs ys

uncons :: [a] -> Maybe (a, [a])
uncons [] = Nothing
uncons (x:xs) = Just (x, xs)

dropWhileEnd :: (a -> Bool) -> [a] -> [a]
dropWhileEnd p = foldr (\x xs -> if p x && null xs then [] else x : xs) []

isPrefixOf, isInfixOf :: Eq a => [a] -> [a] -> Bool
isPrefixOf [] _ = True
isPrefixOf _ [] = False
isPrefixOf (x:xs) (y:ys) = if x == y then isPrefixOf xs ys else False
isInfixOf needle haystack = any (isPrefixOf needle) (tails haystack)
