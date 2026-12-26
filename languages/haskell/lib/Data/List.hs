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
  , (!?)
  , (\\)
  , List
  , delete
  , deleteBy
  , deleteFirstsBy
  , elemIndices
  , findIndex
  , findIndices
  , foldl1'
  , genericDrop
  , genericIndex
  , genericLength
  , genericReplicate
  , genericSplitAt
  , genericTake
  , insert
  , insertBy
  , intersect
  , intersectBy
  , isSubsequenceOf
  , mapAccumR
  , maximumBy
  , minimumBy
  , nubBy
  , singleton
  , union
  , unionBy
  , unsnoc
  , unzip4
  , unzip5
  , unzip6
  , unzip7
  , zip4
  , zip5
  , zip6
  , zip7
  , zipWith4
  , zipWith5
  , zipWith6
  , zipWith7
  ) where

import Prelude

infix 5 \\
infixl 9 !?

type List = []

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
nub = nubBy (==)

nubBy :: (a -> a -> Bool) -> [a] -> [a]
nubBy eq l = go l []
  where
    go [] _ = []
    go (y:ys) xs = if seen y xs then go ys xs else y : go ys (y : xs)
    seen _ [] = False
    seen y (x:xs) = x `eq` y || seen y xs

group :: Eq a => [a] -> [[a]]
group = groupBy (==)

groupBy :: (a -> a -> Bool) -> [a] -> [[a]]
groupBy _ [] = []
groupBy eq (x:xs) = let (ys, zs) = span (eq x) xs in (x : ys) : groupBy eq zs

find :: Foldable t => (a -> Bool) -> t a -> Maybe a
find p t = listFind p (toList t)

listFind :: (a -> Bool) -> [a] -> Maybe a
listFind _ [] = Nothing
listFind p (x:xs) = if p x then Just x else listFind p xs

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

-- The state passes through the structure from the left, and the result is as lazy as `traverse`.
newtype StateL s a = StateL (s -> (s, a))

runStateL :: StateL s a -> s -> (s, a)
runStateL (StateL f) = f

instance Functor (StateL s) where
  fmap f (StateL k) = StateL (\s -> let (s', v) = k s in (s', f v))

instance Applicative (StateL s) where
  pure x = StateL (\s -> (s, x))
  StateL kf <*> StateL kv = StateL (\s ->
    let (s', f) = kf s
        (s'', v) = kv s'
    in (s'', f v))
  liftA2 f (StateL kx) (StateL ky) = StateL (\s ->
    let (s', x) = kx s
        (s'', y) = ky s'
    in (s'', f x y))

-- The same from the right.
newtype StateR s a = StateR (s -> (s, a))

runStateR :: StateR s a -> s -> (s, a)
runStateR (StateR f) = f

instance Functor (StateR s) where
  fmap f (StateR k) = StateR (\s -> let (s', v) = k s in (s', f v))

instance Applicative (StateR s) where
  pure x = StateR (\s -> (s, x))
  StateR kf <*> StateR kv = StateR (\s ->
    let (s', v) = kv s
        (s'', f) = kf s'
    in (s'', f v))
  liftA2 f (StateR kx) (StateR ky) = StateR (\s ->
    let (s', y) = ky s
        (s'', x) = kx s'
    in (s'', f x y))

mapAccumL :: Traversable t => (s -> a -> (s, b)) -> s -> t a -> (s, t b)
mapAccumL f s t = runStateL (traverse (\x -> StateL (\s' -> f s' x)) t) s

mapAccumR :: Traversable t => (s -> a -> (s, b)) -> s -> t a -> (s, t b)
mapAccumR f s t = runStateR (traverse (\x -> StateR (\s' -> f s' x)) t) s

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

(!?) :: [a] -> Int -> Maybe a
xs !? n = if n < 0 then Nothing else go xs n
  where
    go [] _ = Nothing
    go (y:ys) i = if i == 0 then Just y else go ys (i - 1)

singleton :: a -> [a]
singleton x = [x]

unsnoc :: [a] -> Maybe ([a], a)
unsnoc = foldr (\x -> Just . maybe ([], x) (\ ~(a, b) -> (x : a, b))) Nothing

elemIndices :: Eq a => a -> [a] -> [Int]
elemIndices x = findIndices (x ==)

findIndex :: (a -> Bool) -> [a] -> Maybe Int
findIndex p xs = case findIndices p xs of
  [] -> Nothing
  i:_ -> Just i

findIndices :: (a -> Bool) -> [a] -> [Int]
findIndices p = go 0
  where
    go _ [] = []
    go i (x:xs) = if p x then i : go (i + 1) xs else go (i + 1) xs

isSubsequenceOf :: Eq a => [a] -> [a] -> Bool
isSubsequenceOf [] _ = True
isSubsequenceOf _ [] = False
isSubsequenceOf a@(x:a') (y:b)
  | x == y = isSubsequenceOf a' b
  | otherwise = isSubsequenceOf a b

delete :: Eq a => a -> [a] -> [a]
delete = deleteBy (==)

deleteBy :: (a -> a -> Bool) -> a -> [a] -> [a]
deleteBy _ _ [] = []
deleteBy eq x (y:ys) = if x `eq` y then ys else y : deleteBy eq x ys

deleteFirstsBy :: (a -> a -> Bool) -> [a] -> [a] -> [a]
deleteFirstsBy eq = foldl (flip (deleteBy eq))

(\\) :: Eq a => [a] -> [a] -> [a]
(\\) = foldl (flip delete)

union :: Eq a => [a] -> [a] -> [a]
union = unionBy (==)

unionBy :: (a -> a -> Bool) -> [a] -> [a] -> [a]
unionBy eq xs ys = xs ++ foldl (flip (deleteBy eq)) (nubBy eq ys) xs

intersect :: Eq a => [a] -> [a] -> [a]
intersect = intersectBy (==)

intersectBy :: (a -> a -> Bool) -> [a] -> [a] -> [a]
intersectBy _ [] _ = []
intersectBy _ _ [] = []
intersectBy eq xs ys = [x | x <- xs, any (eq x) ys]

insert :: Ord a => a -> [a] -> [a]
insert e ls = insertBy compare e ls

insertBy :: (a -> a -> Ordering) -> a -> [a] -> [a]
insertBy _ x [] = [x]
insertBy cmp x ys@(y:ys') = case cmp x y of
  GT -> y : insertBy cmp x ys'
  _ -> x : ys

maximumBy :: Foldable t => (a -> a -> Ordering) -> t a -> a
maximumBy cmp t = case foldl' pick Nothing t of
  Nothing -> errorWithoutStackTrace "maximumBy: empty structure"
  Just x -> x
  where
    pick Nothing y = Just $! y
    pick (Just x) y = Just $! (case cmp x y of { GT -> x; _ -> y })

minimumBy :: Foldable t => (a -> a -> Ordering) -> t a -> a
minimumBy cmp t = case foldl' pick Nothing t of
  Nothing -> errorWithoutStackTrace "minimumBy: empty structure"
  Just x -> x
  where
    pick Nothing y = Just $! y
    pick (Just x) y = Just $! (case cmp x y of { GT -> y; _ -> x })

foldl1' :: (a -> a -> a) -> [a] -> a
foldl1' f (x:xs) = foldl' f x xs
foldl1' _ [] = error "Prelude.foldl1': empty list"

-- Lazy in the number. At Int and Integer GHC adds up strictly, with the same result.
genericLength :: Num i => [a] -> i
genericLength [] = 0
genericLength (_:l) = 1 + genericLength l

genericTake :: Integral i => i -> [a] -> [a]
genericTake n _ | n <= 0 = []
genericTake _ [] = []
genericTake n (x:xs) = x : genericTake (n - 1) xs

genericDrop :: Integral i => i -> [a] -> [a]
genericDrop n xs | n <= 0 = xs
genericDrop _ [] = []
genericDrop n (_:xs) = genericDrop (n - 1) xs

genericSplitAt :: Integral i => i -> [a] -> ([a], [a])
genericSplitAt n xs | n <= 0 = ([], xs)
genericSplitAt _ [] = ([], [])
genericSplitAt n (x:xs) = (x : xs', xs'')
  where (xs', xs'') = genericSplitAt (n - 1) xs

genericIndex :: Integral i => [a] -> i -> a
genericIndex (x:_) 0 = x
genericIndex (_:xs) n
  | n > 0 = genericIndex xs (n - 1)
  | otherwise = errorWithoutStackTrace "List.genericIndex: negative argument."
genericIndex _ _ = errorWithoutStackTrace "List.genericIndex: index too large."

genericReplicate :: Integral i => i -> a -> [a]
genericReplicate n x = genericTake n (repeat x)

zip4 :: [a] -> [b] -> [c] -> [d] -> [(a, b, c, d)]
zip4 = zipWith4 (,,,)

zipWith4 :: (a -> b -> c -> d -> r) -> [a] -> [b] -> [c] -> [d] -> [r]
zipWith4 z (a:as) (b:bs) (c:cs) (d:ds) = z a b c d : zipWith4 z as bs cs ds
zipWith4 _ _ _ _ _ = []

unzip4 :: [(a, b, c, d)] -> ([a], [b], [c], [d])
unzip4 = foldr
  (\(a, b, c, d) ~(as, bs, cs, ds) -> (a : as, b : bs, c : cs, d : ds))
  ([], [], [], [])

zip5 :: [a] -> [b] -> [c] -> [d] -> [e] -> [(a, b, c, d, e)]
zip5 = zipWith5 (,,,,)

zipWith5 :: (a -> b -> c -> d -> e -> r) -> [a] -> [b] -> [c] -> [d] -> [e] -> [r]
zipWith5 z (a:as) (b:bs) (c:cs) (d:ds) (e:es) = z a b c d e : zipWith5 z as bs cs ds es
zipWith5 _ _ _ _ _ _ = []

unzip5 :: [(a, b, c, d, e)] -> ([a], [b], [c], [d], [e])
unzip5 = foldr
  (\(a, b, c, d, e) ~(as, bs, cs, ds, es) -> (a : as, b : bs, c : cs, d : ds, e : es))
  ([], [], [], [], [])

zip6 :: [a] -> [b] -> [c] -> [d] -> [e] -> [f] -> [(a, b, c, d, e, f)]
zip6 = zipWith6 (,,,,,)

zipWith6 :: (a -> b -> c -> d -> e -> f -> r) -> [a] -> [b] -> [c] -> [d] -> [e] -> [f] -> [r]
zipWith6 z (a:as) (b:bs) (c:cs) (d:ds) (e:es) (f:fs) = z a b c d e f : zipWith6 z as bs cs ds es fs
zipWith6 _ _ _ _ _ _ _ = []

unzip6 :: [(a, b, c, d, e, f)] -> ([a], [b], [c], [d], [e], [f])
unzip6 = foldr
  (\(a, b, c, d, e, f) ~(as, bs, cs, ds, es, fs) -> (a : as, b : bs, c : cs, d : ds, e : es, f : fs))
  ([], [], [], [], [], [])

zip7 :: [a] -> [b] -> [c] -> [d] -> [e] -> [f] -> [g] -> [(a, b, c, d, e, f, g)]
zip7 = zipWith7 (,,,,,,)

zipWith7 :: (a -> b -> c -> d -> e -> f -> g -> r) -> [a] -> [b] -> [c] -> [d] -> [e] -> [f] -> [g] -> [r]
zipWith7 z (a:as) (b:bs) (c:cs) (d:ds) (e:es) (f:fs) (g:gs) = z a b c d e f g : zipWith7 z as bs cs ds es fs gs
zipWith7 _ _ _ _ _ _ _ _ = []

unzip7 :: [(a, b, c, d, e, f, g)] -> ([a], [b], [c], [d], [e], [f], [g])
unzip7 = foldr
  (\(a, b, c, d, e, f, g) ~(as, bs, cs, ds, es, fs, gs) -> (a : as, b : bs, c : cs, d : ds, e : es, f : fs, g : gs))
  ([], [], [], [], [], [], [])
