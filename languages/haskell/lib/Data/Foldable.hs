-- Data.Foldable (ADR 0069).
module Data.Foldable
  ( Foldable (..)
  , traverse_
  , for_
  , sequenceA_
  , asum
  , concat
  , concatMap
  , and
  , or
  , any
  , all
  , notElem
  ) where

import Prelude hiding (foldr, foldl, foldl', foldMap, toList, null, length, elem, notElem, sum, product, maximum, minimum, concat, concatMap, and, or, any, all)
import qualified Prelude as P
import Control.Applicative (Alternative (..))
import Data.Monoid (Dual (..), Endo (..), Sum (..), Product (..), All (..), Any (..), (<>))

class Foldable t where
  fold :: Monoid m => t m -> m
  foldMap :: Monoid m => (a -> m) -> t a -> m
  foldr :: (a -> b -> b) -> b -> t a -> b
  foldl :: (b -> a -> b) -> b -> t a -> b
  foldl' :: (b -> a -> b) -> b -> t a -> b
  toList :: t a -> [a]
  null :: t a -> Bool
  length :: t a -> Int
  elem :: Eq a => a -> t a -> Bool
  maximum :: Ord a => t a -> a
  minimum :: Ord a => t a -> a
  sum :: Num a => t a -> a
  product :: Num a => t a -> a

  fold = foldMap id
  foldMap f = foldr (mappend . f) mempty
  foldr f z t = appEndo (foldMap (Endo . f) t) z
  foldl f z t = appEndo (getDual (foldMap (Dual . Endo . flip f) t)) z
  foldl' f z0 xs = foldr (\x k z -> let z' = f z x in prim'seq z' (k z')) id xs z0
  toList = foldr (:) []
  null = foldr (\_ _ -> False) True
  length = foldl' (\c _ -> c + 1) 0
  elem = any . (==)
  maximum xs = P.maximum (toList xs)
  minimum xs = P.minimum (toList xs)
  sum = getSum . foldMap Sum
  product = getProduct . foldMap Product

instance Foldable [] where
  foldr = P.foldr
  foldl = P.foldl
  foldl' = P.foldl'
  toList x = x
  null [] = True
  null _ = False
  length = P.length
  elem = P.elem

instance Foldable Maybe where
  foldMap _ Nothing = mempty
  foldMap f (Just x) = f x
  foldr _ z Nothing = z
  foldr f z (Just x) = f x z
  foldl _ z Nothing = z
  foldl f z (Just x) = f z x

instance Foldable (Either a) where
  foldMap _ (Left _) = mempty
  foldMap f (Right y) = f y
  foldr _ z (Left _) = z
  foldr f z (Right y) = f y z
  foldl _ z (Left _) = z
  foldl f z (Right y) = f z y

traverse_ :: (Foldable t, Applicative f) => (a -> f b) -> t a -> f ()
traverse_ f = foldr (\x acc -> f x *> acc) (pure ())

for_ :: (Foldable t, Applicative f) => t a -> (a -> f b) -> f ()
for_ = flip traverse_

sequenceA_ :: (Foldable t, Applicative f) => t (f a) -> f ()
sequenceA_ = foldr (*>) (pure ())

asum :: (Foldable t, Alternative f) => t (f a) -> f a
asum = foldr (<|>) empty

concat :: Foldable t => t [a] -> [a]
concat = fold

concatMap :: Foldable t => (a -> [b]) -> t a -> [b]
concatMap = foldMap

and :: Foldable t => t Bool -> Bool
and = getAll . foldMap All

or :: Foldable t => t Bool -> Bool
or = getAny . foldMap Any

any :: Foldable t => (a -> Bool) -> t a -> Bool
any p = getAny . foldMap (Any . p)

all :: Foldable t => (a -> Bool) -> t a -> Bool
all p = getAll . foldMap (All . p)

notElem :: (Foldable t, Eq a) => a -> t a -> Bool
notElem x = not . elem x
