-- Non-empty lists (ADR 0200), from base 4.20.2.0.
module Data.List.NonEmpty (
     NonEmpty(..)

   , map
   , intersperse
   , scanl
   , scanr
   , scanl1
   , scanr1
   , transpose
   , sortBy
   , sortWith
   , length
   , head
   , tail
   , last
   , init
   , singleton
   , (<|), cons
   , uncons
   , unfoldr
   , sort
   , sortOn
   , reverse
   , inits
   , inits1
   , tails
   , tails1
   , append
   , appendList
   , prependList
   , iterate
   , repeat
   , cycle
   , unfold
   , insert
   , some1
   , take
   , drop
   , splitAt
   , takeWhile
   , dropWhile
   , span
   , break
   , filter
   , partition
   , group
   , groupBy
   , groupWith
   , groupAllWith
   , group1
   , groupBy1
   , groupWith1
   , groupAllWith1
   , permutations
   , permutations1
   , isPrefixOf
   , nub
   , nubBy
   , (!!)
   , zip
   , zipWith
   , unzip
   , fromList
   , toList
   , nonEmpty
   , xor
   ) where

import Prelude hiding
  (break, cycle, drop, dropWhile, filter, head, init, iterate, last, length, map, repeat, reverse
  , scanl, scanl1, scanr, scanr1, span, splitAt, tail, take, takeWhile, toList, unzip, zip
  , zipWith, (!!))
import qualified Prelude

import Control.Applicative (Alternative (many))
import qualified Data.Foldable as Foldable
import Data.Function (on)
import qualified Data.List as List
import Data.Ord (comparing)

infixr 5 <|

length :: NonEmpty a -> Int
length (_ :| xs) = 1 + Prelude.length xs

xor :: NonEmpty Bool -> Bool
xor (x :| xs)   = foldr xor' x xs
  where xor' True y  = not y
        xor' False y = y

unfold :: (a -> (b, Maybe a)) -> a -> NonEmpty b
unfold f a = case f a of
  (b, Nothing) -> b :| []
  (b, Just c)  -> b <| unfold f c

nonEmpty :: [a] -> Maybe (NonEmpty a)
nonEmpty []     = Nothing
nonEmpty (a:as) = Just (a :| as)

uncons :: NonEmpty a -> (a, Maybe (NonEmpty a))
uncons ~(a :| as) = (a, nonEmpty as)

unfoldr :: (a -> (b, Maybe a)) -> a -> NonEmpty b
unfoldr f a = case f a of
  (b, mc) -> b :| maybe [] go mc
 where
    go c = case f c of
      (d, me) -> d : maybe [] go me

head :: NonEmpty a -> a
head (a :| _) = a

tail :: NonEmpty a -> [a]
tail (_ :| as) = as

last :: NonEmpty a -> a
last ~(a :| as) = List.last (a : as)

init :: NonEmpty a -> [a]
init ~(a :| as) = List.init (a : as)

singleton :: a -> NonEmpty a
singleton a = a :| []

(<|) :: a -> NonEmpty a -> NonEmpty a
a <| ~(b :| bs) = a :| b : bs

cons :: a -> NonEmpty a -> NonEmpty a
cons = (<|)

sort :: Ord a => NonEmpty a -> NonEmpty a
sort = lift List.sort

sortOn :: Ord b => (a -> b) -> NonEmpty a -> NonEmpty a
sortOn f = lift (List.sortOn f)

fromList :: [a] -> NonEmpty a
fromList (a:as) = a :| as
fromList [] = error "NonEmpty.fromList: empty list"

toList :: NonEmpty a -> [a]
toList ~(a :| as) = a : as

lift :: Foldable f => ([a] -> [b]) -> f a -> NonEmpty b
lift f = fromList . f . Foldable.toList

map :: (a -> b) -> NonEmpty a -> NonEmpty b
map f ~(a :| as) = f a :| fmap f as

inits :: Foldable f => f a -> NonEmpty [a]
inits = fromList . List.inits . Foldable.toList

inits1 :: NonEmpty a -> NonEmpty (NonEmpty a)
inits1 =
  fromList . Prelude.map fromList . List.drop 1 . List.inits . Foldable.toList

tails   :: Foldable f => f a -> NonEmpty [a]
tails = fromList . List.tails . Foldable.toList

tails1 :: NonEmpty a -> NonEmpty (NonEmpty a)
tails1 =
  fromList . Prelude.map fromList . List.init . List.tails . Foldable.toList

insert  :: (Foldable f, Ord a) => a -> f a -> NonEmpty a
insert a = fromList . listInsert a . Foldable.toList

some1 :: Alternative f => f a -> f (NonEmpty a)
some1 x = liftA2 (:|) x (many x)

scanl   :: Foldable f => (b -> a -> b) -> b -> f a -> NonEmpty b
scanl f z = fromList . List.scanl f z . Foldable.toList

scanr   :: Foldable f => (a -> b -> b) -> b -> f a -> NonEmpty b
scanr f z = fromList . List.scanr f z . Foldable.toList

scanl1 :: (a -> a -> a) -> NonEmpty a -> NonEmpty a
scanl1 f ~(a :| as) = fromList (List.scanl f a as)

scanr1 :: (a -> a -> a) -> NonEmpty a -> NonEmpty a
scanr1 f ~(a :| as) = fromList (List.scanr1 f (a:as))

intersperse :: a -> NonEmpty a -> NonEmpty a
intersperse a ~(b :| bs) = b :| case bs of
    [] -> []
    _ -> a : List.intersperse a bs

iterate :: (a -> a) -> a -> NonEmpty a
iterate f a = a :| List.iterate f (f a)

cycle :: NonEmpty a -> NonEmpty a
cycle = fromList . List.cycle . toList

reverse :: NonEmpty a -> NonEmpty a
reverse = lift List.reverse

repeat :: a -> NonEmpty a
repeat a = a :| List.repeat a

take :: Int -> NonEmpty a -> [a]
take n = List.take n . toList

drop :: Int -> NonEmpty a -> [a]
drop n = List.drop n . toList

splitAt :: Int -> NonEmpty a -> ([a],[a])
splitAt n = List.splitAt n . toList

takeWhile :: (a -> Bool) -> NonEmpty a -> [a]
takeWhile p = List.takeWhile p . toList

dropWhile :: (a -> Bool) -> NonEmpty a -> [a]
dropWhile p = List.dropWhile p . toList

span :: (a -> Bool) -> NonEmpty a -> ([a], [a])
span p = List.span p . toList

break :: (a -> Bool) -> NonEmpty a -> ([a], [a])
break p = span (not . p)

filter :: (a -> Bool) -> NonEmpty a -> [a]
filter p = List.filter p . toList

partition :: (a -> Bool) -> NonEmpty a -> ([a], [a])
partition p = List.partition p . toList

group :: (Foldable f, Eq a) => f a -> [NonEmpty a]
group = groupBy (==)

groupBy :: Foldable f => (a -> a -> Bool) -> f a -> [NonEmpty a]
groupBy eq0 = go eq0 . Foldable.toList
  where
    go _  [] = []
    go eq (x : xs) = (x :| ys) : groupBy eq zs
      where (ys, zs) = List.span (eq x) xs

groupWith :: (Foldable f, Eq b) => (a -> b) -> f a -> [NonEmpty a]
groupWith f = groupBy ((==) `on` f)

groupAllWith :: (Ord b) => (a -> b) -> [a] -> [NonEmpty a]
groupAllWith f = groupWith f . List.sortBy (compare `on` f)

group1 :: Eq a => NonEmpty a -> NonEmpty (NonEmpty a)
group1 = groupBy1 (==)

groupBy1 :: (a -> a -> Bool) -> NonEmpty a -> NonEmpty (NonEmpty a)
groupBy1 eq (x :| xs) = (x :| ys) :| groupBy eq zs
  where (ys, zs) = List.span (eq x) xs

groupWith1 :: (Eq b) => (a -> b) -> NonEmpty a -> NonEmpty (NonEmpty a)
groupWith1 f = groupBy1 ((==) `on` f)

groupAllWith1 :: (Ord b) => (a -> b) -> NonEmpty a -> NonEmpty (NonEmpty a)
groupAllWith1 f = groupWith1 f . sortWith f

permutations            :: [a] -> NonEmpty [a]
permutations xs0        =  xs0 :| perms xs0 []
  where
    perms []     _  = []
    perms (t:ts) is = foldr interleave (perms ts (t:is)) (permutations is)
      where interleave    xs     r = let (_,zs) = interleave' id xs r in zs
            interleave' _ []     r = (ts, r)
            interleave' f (y:ys) r = let (us,zs) = interleave' (f . (y:)) ys r
                                     in  (y:us, f (t:y:us) : zs)

permutations1 :: NonEmpty a -> NonEmpty (NonEmpty a)
permutations1 xs = fromList <$> permutations (toList xs)

isPrefixOf :: Eq a => [a] -> NonEmpty a -> Bool
isPrefixOf [] _ = True
isPrefixOf (y:ys) (x :| xs) = (y == x) && listIsPrefixOf ys xs

(!!) :: NonEmpty a -> Int -> a
(!!) ~(x :| xs) n
  | n == 0 = x
  | n > 0  = xs List.!! (n - 1)
  | otherwise = error "NonEmpty.!! negative index"
infixl 9 !!

zip :: NonEmpty a -> NonEmpty b -> NonEmpty (a,b)
zip ~(x :| xs) ~(y :| ys) = (x, y) :| List.zip xs ys

zipWith :: (a -> b -> c) -> NonEmpty a -> NonEmpty b -> NonEmpty c
zipWith f ~(x :| xs) ~(y :| ys) = f x y :| List.zipWith f xs ys

unzip :: Functor f => f (a,b) -> (f a, f b)
unzip xs = (fst <$> xs, snd <$> xs)

nub :: Eq a => NonEmpty a -> NonEmpty a
nub = nubBy (==)

nubBy :: (a -> a -> Bool) -> NonEmpty a -> NonEmpty a
nubBy eq (a :| as) = a :| listNubBy eq (List.filter (\b -> not (eq a b)) as)

transpose :: NonEmpty (NonEmpty a) -> NonEmpty (NonEmpty a)
transpose = fmap fromList
          . fromList . List.transpose . toList
          . fmap toList

sortBy :: (a -> a -> Ordering) -> NonEmpty a -> NonEmpty a
sortBy f = lift (List.sortBy f)

sortWith :: Ord o => (a -> o) -> NonEmpty a -> NonEmpty a
sortWith = sortBy . comparing

append :: NonEmpty a -> NonEmpty a -> NonEmpty a
append = (<>)

appendList :: NonEmpty a -> [a] -> NonEmpty a
appendList (x :| xs) ys = x :| xs <> ys

prependList :: [a] -> NonEmpty a -> NonEmpty a
prependList ls ne = case ls of
  [] -> ne
  (x : xs) -> x :| xs <> toList ne

-- Data.List does not have these yet (ADR 0197).
listInsert :: Ord a => a -> [a] -> [a]
listInsert x [] = [x]
listInsert x ys@(y:ys') = case compare x y of
  GT -> y : listInsert x ys'
  _ -> x : ys

listIsPrefixOf :: Eq a => [a] -> [a] -> Bool
listIsPrefixOf [] _ = True
listIsPrefixOf _ [] = False
listIsPrefixOf (x:xs) (y:ys) = x == y && listIsPrefixOf xs ys

listNubBy :: (a -> a -> Bool) -> [a] -> [a]
listNubBy eq l = go l []
  where
    go [] _ = []
    go (y:ys) xs
      | any (\x -> eq x y) xs = go ys xs
      | otherwise = y : go ys (y : xs)
